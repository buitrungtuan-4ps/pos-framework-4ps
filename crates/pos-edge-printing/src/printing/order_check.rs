// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order check: every line of one fire on one slip, for the pass or a runner
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 1).
//!
//! A kitchen ticket is one line at one station; the pass needs the whole fire, to know when a table's
//! food is all up. The slip names the order and its table, then lists each fired line under the
//! station that makes it, exactly as that station's ticket prints it. It carries no price and no
//! buyer: it is the kitchen's paper, not the guest's.
//!
//! No store printed one before bindings existed, so it prints only where a binding of
//! `sales.order_line.fired` and `PRINT_DOCUMENT_KIND_ORDER_CHECK` asks: at the till's printer, at a
//! named station (failing over once to its backup), or at a named printer.

use pos_ports::printer::{PrintBlock, PrintDocument, PrintJob, TextStyle};
use pos_proto::devices::PublishedDevice;
use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::ids::{EventId, StationId, StoreId};
use pos_proto::receipt::PrintDocumentKind;

use crate::app::{EdgeSession, FiredLine};
use crate::line_notes::NoteText;
use crate::paper_labels::PaperLabels;
use crate::printing::devices::{TillPrinting, guest_printer, is_printer, station_printer};
use crate::printing::documents::centred;
use crate::printing::language::ticket_language;
use crate::printing::plan::{PlannedTarget, plan};
use crate::printing::tickets::{TicketLine, line_blocks, ticket_line};
use crate::printing::{PrintOutcome, Printers};

/// One station's part of an order check: its name and the lines of the fire it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderCheckStation {
    /// The station's name as the store's plan spells it.
    pub station: String,
    /// The lines fired to it, in the order they were fired.
    pub lines: Vec<TicketLine>,
}

/// The order check for one fire: the heading, the table (when the order has one) and the order's
/// short `reference`, then each station's name with its lines under it.
///
/// The table leads, double-size, because a runner reads it from across the pass; the reference
/// follows so two orders at one table are told apart. A line prints as on its kitchen ticket.
#[must_use]
pub fn order_check_document(
    reference: &str,
    table: Option<&str>,
    stations: &[OrderCheckStation],
    labels: &PaperLabels,
) -> PrintDocument {
    let heading = |line: String, double_size: bool| PrintBlock::Text {
        line,
        style: TextStyle {
            emphasised: true,
            double_size,
            centred: false,
        },
    };
    let mut blocks = vec![centred(labels.order_check, true)];
    if let Some(table) = table {
        blocks.push(heading(table.to_owned(), true));
    }
    blocks.push(heading(format!("#{reference}"), table.is_none()));
    for station in stations {
        blocks.push(PrintBlock::Feed { lines: 1 });
        blocks.push(heading(format!("[{}]", station.station), false));
        for line in &station.lines {
            blocks.extend(line_blocks(line, labels));
        }
    }
    blocks.push(PrintBlock::Cut);
    PrintDocument { blocks }
}

/// The lines of one fire grouped under their stations, in the order each station first appears,
/// each line named in `language` as its ticket names it ([`ticket_line`]).
///
/// A station the plan does not name prints its identifier rather than a blank, for the reason an
/// unnamed item does: a runner can still match the slip to a screen.
#[must_use]
pub fn order_check_stations(
    session: &EdgeSession,
    fired: &[(&FiredLine, Option<&NoteText>)],
    language: Option<&str>,
) -> Vec<OrderCheckStation> {
    let mut grouped: Vec<(StationId, OrderCheckStation)> = Vec::new();
    for (line, note) in fired {
        let ticket = ticket_line(session, line, *note, language);
        if let Some((_, station)) = grouped.iter_mut().find(|(id, _)| *id == line.station_id) {
            station.lines.push(ticket);
            continue;
        }
        let station = session.stations.station(line.station_id).map_or_else(
            || line.station_id.to_string(),
            |station| station.name.as_str().to_owned(),
        );
        grouped.push((
            line.station_id,
            OrderCheckStation {
                station,
                lines: vec![ticket],
            },
        ));
    }
    grouped.into_iter().map(|(_, station)| station).collect()
}

/// One order's lines of one fire, as its order check prints them.
#[derive(Debug)]
pub struct FiredOrder<'a> {
    /// The store.
    pub store_id: StoreId,
    /// The fire's first line's id: the base of every copy's job id, so a retry prints each once.
    pub job_id: EventId,
    /// The order's short reference, as its kitchen tickets print it.
    pub reference: &'a str,
    /// The table's label, for an order that sits at one.
    pub table: Option<&'a str>,
    /// The fired lines, in the order they were fired, each with the guest note the edge holds.
    pub lines: &'a [(&'a FiredLine, Option<&'a NoteText>)],
    /// The order's channel, which a binding may be limited to.
    pub channel: SalesChannel,
}

impl Printers {
    /// Prints `order`'s order check as the store's bindings plan `sales.order_line.fired` ×
    /// `PRINT_DOCUMENT_KIND_ORDER_CHECK`. `None` when the plan prints none, which is every store
    /// with no such binding; otherwise the first outcome that is not printed or queued, or else the
    /// first.
    pub async fn print_planned_order_check(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        order: &FiredOrder<'_>,
    ) -> Option<PrintOutcome> {
        let planned = plan(
            &session.receipt.print_bindings,
            EventType::SalesOrderLineFired,
            PrintDocumentKind::OrderCheck,
            order.channel,
        );
        let mut outcomes = Vec::new();
        for print in planned.iter().filter(|print| print.copies > 0) {
            let (printing, device) = match check_printer(session, till, &print.target) {
                Ok(found) => found,
                Err(outcome) => {
                    outcomes.push(outcome);
                    continue;
                }
            };
            let language = match printing {
                Some(station) => ticket_language(session, station),
                None => session.display_language.clone(),
            };
            let labels = PaperLabels::for_store(language.as_deref(), self.can_rasterise());
            let stations = order_check_stations(session, order.lines, language.as_deref());
            for copy in 1..=print.copies {
                let job = PrintJob {
                    job_id: print.job_id(order.job_id, copy),
                    store_id: order.store_id,
                    station_id: printing,
                    document: order_check_document(order.reference, order.table, &stations, labels),
                };
                outcomes.push(self.dispatch(session, device, job).await);
            }
        }
        let first = outcomes.first().copied()?;
        Some(
            outcomes
                .into_iter()
                .find(|outcome| {
                    !matches!(outcome, PrintOutcome::Printed | PrintOutcome::QueuedToAgent)
                })
                .unwrap_or(first),
        )
    }
}

/// The printer a planned order check goes to, and the station it serves, if any.
fn check_printer<'a>(
    session: &'a EdgeSession,
    till: &TillPrinting,
    target: &PlannedTarget,
) -> Result<(Option<StationId>, &'a PublishedDevice), PrintOutcome> {
    match target {
        PlannedTarget::Default | PlannedTarget::Till => {
            guest_printer(&session.devices, till).map(|device| (None, device))
        }
        PlannedTarget::Station(station) => {
            station_printer(&session.devices, &session.stations, *station)
                .map(|(printing, device)| (Some(printing), device))
                .ok_or(PrintOutcome::NoPrinter)
        }
        PlannedTarget::Printer(device_id) => session
            .devices
            .devices()
            .iter()
            .find(|device| device.device_id == *device_id && is_printer(device))
            .map(|device| (device.station_id, device))
            .ok_or(PrintOutcome::NoPrinter),
        // The order check's table takes no line's station; the plan skipped a binding naming one.
        PlannedTarget::LineStation => Err(PrintOutcome::NoPrinter),
    }
}
