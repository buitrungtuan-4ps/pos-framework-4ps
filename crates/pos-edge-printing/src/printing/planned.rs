// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A fired line's kitchen tickets, as the store's print bindings plan them
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)):
//! today's ticket where no binding names the pair, and otherwise each bound copy at its station or
//! printer, with the binding's named template where the store holds it (decision 2); and a settled
//! bill's receipt, its original and its configured copies.

use pos_ports::printer::PrintJob;
use pos_proto::devices::PublishedDevice;
use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::ids::{EventId, StationId, StoreId};
use pos_proto::receipt::PrintDocumentKind;

use pos_core::billing::BillTotals;
use pos_proto::ids::BillId;
use pos_proto::time::Timestamp;

use crate::app::{
    BuyerDetails, EdgeSession, FiredLine, IssuedInvoiceRef, ReceiptCopy, ReceiptLine,
};
use crate::line_notes::NoteText;
use crate::paper_labels::PaperLabels;
use crate::printing::devices::{TillPrinting, guest_printer, is_printer, station_printer};
use crate::printing::language::ticket_language;
use crate::printing::plan::{PlannedTarget, plan};
use crate::printing::template::TemplatePrint;
use crate::printing::tickets::ticket_at;
use crate::printing::{PrintOutcome, Printers};
use pos_edge_app::labels::LabelGrid;

/// The `tracing` target this module logs under.
const LOG_TARGET: &str = "pos_edge::printing::planned";

/// The ticket of one fired line: the store, the line's own id as the job key, what the kitchen
/// calls it, the line, its guest note, its order's channel and the tenant's grid.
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
    /// The tenant's translation grid, which a named template's lines are read from.
    pub grid: &'a LabelGrid,
}

impl Printers {
    /// Prints `ticket` as the store's bindings plan `sales.order_line.fired` ×
    /// `PRINT_DOCUMENT_KIND_KITCHEN_TICKET`: with none, exactly [`Self::print_ticket`]'s one
    /// ticket. A binding that names a template the store holds for kitchen tickets prints its header
    /// lines above the ticket and its footer lines below, in the station's language and then
    /// English; one the store does not hold prints the ticket as before. Answers the first outcome
    /// that is not printed or queued, or else the first; a plan that prints nothing answers
    /// [`PrintOutcome::NoPrinter`].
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
            let Some((printing, device)) = ticket_printer(session, ticket.fired, &print.target)
            else {
                tracing::info!(target: LOG_TARGET, "no printer for a planned kitchen ticket; the kitchen display still has the order");
                outcomes.push(PrintOutcome::NoPrinter);
                continue;
            };
            let template = print
                .template_id
                .as_deref()
                .and_then(|id| {
                    session
                        .receipt
                        .document_template(id, PrintDocumentKind::KitchenTicket)
                })
                .map(|named| {
                    let language = ticket_language(session, printing);
                    let words = PaperLabels::for_store(language.as_deref(), self.can_rasterise());
                    TemplatePrint::of(&named.as_receipt_template(), ticket.grid, words, &[])
                });
            for copy in 1..=print.copies {
                let document = TemplatePrint::applied(
                    template.as_ref(),
                    ticket_at(
                        session,
                        self.can_rasterise(),
                        printing,
                        ticket.reference,
                        ticket.fired,
                        ticket.note,
                    ),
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
}

/// The printer a planned ticket goes to, and the station whose cooks read it.
fn ticket_printer<'a>(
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

/// A settled bill's receipt as the bindings plan it: the original and the copies.
#[derive(Debug)]
pub struct SettledReceipt<'a> {
    /// The store.
    pub store_id: StoreId,
    /// The bill.
    pub bill_id: BillId,
    /// The bill's own id: the original's job key, and the base of every copy's.
    pub job_id: EventId,
    /// The receipt number and the e-invoice the settle issued.
    pub receipt: (u64, Option<&'a IssuedInvoiceRef>),
    /// What was sold.
    pub lines: &'a [ReceiptLine],
    /// The bill's totals.
    pub totals: &'a BillTotals,
    /// The captured buyer, which only the original prints.
    pub buyer: Option<&'a BuyerDetails>,
    /// The original's template, and the copies', which withholds every personal value.
    pub templates: (Option<&'a TemplatePrint>, Option<&'a TemplatePrint>),
    /// The order's channel, which a binding may be limited to.
    pub channel: SalesChannel,
    /// When the copies are printed.
    pub printed_time: Timestamp,
}

/// What came of one planned paper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedOutcome {
    /// The binding it came from, or `None` for today's print.
    pub binding_id: Option<String>,
    /// Which copy of that binding, counted from 1.
    pub copy: u8,
    /// What came of it.
    pub outcome: PrintOutcome,
}

impl Printers {
    /// Prints `receipt` as the store's bindings plan `billing.bill.settled` ×
    /// `PRINT_DOCUMENT_KIND_RECEIPT` (ADR-0297 decisions 3 and 4): with none, exactly the one
    /// receipt at the till's printer under the bill's id. The first paper is the original; every
    /// later one, at any printer, is a copy marked COPY that prints no personal value and is not a
    /// reprint. A printer the store does not publish, or one that serves a station, prints nothing
    /// and answers [`PrintOutcome::NoPrinter`]. Answers each paper's outcome, in order.
    pub async fn print_planned_receipts(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        receipt: &SettledReceipt<'_>,
    ) -> Vec<PlannedOutcome> {
        let planned = plan(
            &session.receipt.print_bindings,
            EventType::BillingBillSettled,
            PrintDocumentKind::Receipt,
            receipt.channel,
        );
        let mut outcomes = Vec::new();
        let mut paper: u32 = 0;
        for print in &planned {
            let device = match receipt_printer_of(session, till, &print.target) {
                Ok(device) => device,
                Err(outcome) => {
                    outcomes.push(PlannedOutcome {
                        binding_id: print.binding_id.clone(),
                        copy: 1,
                        outcome,
                    });
                    continue;
                }
            };
            for copy in 1..=print.copies {
                paper += 1;
                let outcome = if paper == 1 {
                    self.original_at(session, till, device, receipt).await
                } else {
                    let job_id = print.job_id(receipt.job_id, copy);
                    self.copy_at(session, till, device, receipt, (job_id, paper))
                        .await
                };
                outcomes.push(PlannedOutcome {
                    binding_id: print.binding_id.clone(),
                    copy,
                    outcome,
                });
            }
        }
        outcomes
    }

    async fn original_at(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        device: &PublishedDevice,
        receipt: &SettledReceipt<'_>,
    ) -> PrintOutcome {
        self.receipt_at(
            (session, till, device),
            (receipt.store_id, receipt.job_id),
            receipt.receipt,
            receipt.lines,
            receipt.totals,
            (receipt.buyer, receipt.templates.0),
        )
        .await
    }

    async fn copy_at(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        device: &PublishedDevice,
        receipt: &SettledReceipt<'_>,
        (job_id, paper): (EventId, u32),
    ) -> PrintOutcome {
        let copy = ReceiptCopy {
            bill_id: receipt.bill_id,
            receipt_number: receipt.receipt.0,
            copy_number: paper,
            reprinted_time: receipt.printed_time,
            lines: receipt.lines.to_vec(),
            totals: receipt.totals.clone(),
            buyer_subject_id: None,
            job_id,
            voided: false,
            invoice: receipt.receipt.1.cloned(),
        };
        self.receipt_copy_at(
            (session, till, device),
            receipt.store_id,
            &copy,
            None,
            receipt.templates.1,
        )
        .await
    }
}

/// The printer a planned receipt goes to: the till's, or a named printer that serves no station.
fn receipt_printer_of<'a>(
    session: &'a EdgeSession,
    till: &TillPrinting,
    target: &PlannedTarget,
) -> Result<&'a PublishedDevice, PrintOutcome> {
    match target {
        PlannedTarget::Default | PlannedTarget::Till => guest_printer(&session.devices, till),
        PlannedTarget::Printer(device_id) => session
            .devices
            .devices()
            .iter()
            .find(|device| {
                device.device_id == *device_id && device.station_id.is_none() && is_printer(device)
            })
            .ok_or(PrintOutcome::NoPrinter),
        // Guest paper never prints at a station; the plan skipped any binding that names one.
        PlannedTarget::LineStation | PlannedTarget::Station(_) => Err(PrintOutcome::NoPrinter),
    }
}
