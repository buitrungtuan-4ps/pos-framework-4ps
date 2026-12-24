// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A fired line's kitchen tickets, as the store's print bindings plan them
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)):
//! today's ticket where no binding names the pair, and otherwise each bound copy at its station or
//! printer.

use pos_ports::printer::PrintJob;
use pos_proto::devices::PublishedDevice;
use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::ids::{EventId, StationId, StoreId};
use pos_proto::receipt::PrintDocumentKind;

use crate::app::{EdgeSession, FiredLine};
use crate::line_notes::NoteText;
use crate::printing::devices::{is_printer, station_printer};
use crate::printing::plan::{PlannedTarget, plan};
use crate::printing::tickets::ticket_at;
use crate::printing::{PrintOutcome, Printers};

/// The `tracing` target this module logs under.
const LOG_TARGET: &str = "pos_edge::printing::planned";

/// The ticket of one fired line: the store, the line's own id as the job key, what the kitchen
/// calls it, the line, its guest note and its order's channel.
#[derive(Debug)]
pub struct FiredTicket<'a> {
    /// The store.
    pub store_id: StoreId,
    /// The line's own id: today's ticket's job key, and the base of every bound copy's.
    pub job_id: EventId,
    /// What the kitchen calls back across the pass.
    pub reference: &'a str,
    /// The fired line.
    pub fired: &'a FiredLine,
    /// The guest note the edge holds for it.
    pub note: Option<&'a NoteText>,
    /// Its order's channel, which a binding may be limited to.
    pub channel: SalesChannel,
}

impl Printers {
    /// Prints `ticket` as the store's bindings plan `sales.order_line.fired` ×
    /// `PRINT_DOCUMENT_KIND_KITCHEN_TICKET`: with none, exactly [`Self::print_ticket`]'s one
    /// ticket. Answers the first outcome that is not printed or queued, or else the first; a plan
    /// that prints nothing answers [`PrintOutcome::NoPrinter`].
    pub async fn print_planned_tickets(
        &self,
        session: &EdgeSession,
        ticket: &FiredTicket<'_>,
    ) -> PrintOutcome {
        let planned = plan(
            &session.receipt.print_bindings,
            EventType::SalesOrderLineFired,
            PrintDocumentKind::KitchenTicket,
            ticket.channel,
        );
        let mut outcomes = Vec::new();
        for print in &planned {
            let Some((printing, device)) =
                self.ticket_printer(session, ticket.fired, &print.target)
            else {
                tracing::info!(target: LOG_TARGET, "no printer for a planned kitchen ticket; the kitchen display still has the order");
                outcomes.push(PrintOutcome::NoPrinter);
                continue;
            };
            for copy in 1..=print.copies {
                let document = ticket_at(
                    session,
                    self.can_rasterise(),
                    printing,
                    ticket.reference,
                    ticket.fired,
                    ticket.note,
                );
                let job = PrintJob {
                    job_id: print.job_id(ticket.job_id, copy),
                    store_id: ticket.store_id,
                    station_id: Some(ticket.fired.station_id),
                    document,
                };
                outcomes.push(self.dispatch(session, device, job).await);
            }
        }
        outcomes
            .iter()
            .copied()
            .find(|outcome| !matches!(outcome, PrintOutcome::Printed | PrintOutcome::QueuedToAgent))
            .or_else(|| outcomes.first().copied())
            .unwrap_or(PrintOutcome::NoPrinter)
    }

    /// The printer a planned ticket goes to, and the station whose cooks read it.
    fn ticket_printer<'a>(
        &self,
        session: &'a EdgeSession,
        fired: &FiredLine,
        target: &PlannedTarget,
    ) -> Option<(StationId, &'a PublishedDevice)> {
        match target {
            PlannedTarget::Default | PlannedTarget::LineStation => {
                station_printer(&session.devices, &session.stations, fired.station_id)
            }
            PlannedTarget::Station(station) => {
                station_printer(&session.devices, &session.stations, *station)
            }
            PlannedTarget::Printer(device_id) => session
                .devices
                .devices()
                .iter()
                .find(|device| device.device_id == *device_id && is_printer(device))
                .map(|device| (device.station_id.unwrap_or(fired.station_id), device)),
            // A kitchen ticket's table takes no till; a binding naming one was skipped by the plan.
            PlannedTarget::Till => None,
        }
    }
}
