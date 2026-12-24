// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a till asks to print: the receipt and its copy, the pre-bill, the shift reports, a ticket
//! and the test page.

use pos_core::billing::BillTotals;
use pos_core::business_date::local_time;
use pos_ports::printer::{PrintBlock, PrintDocument, PrintJob, TextStyle};
use pos_proto::devices::PublishedDevice;
use pos_proto::ids::{DeviceId, EventId, StoreId};

use crate::app::{
    BuyerDetails, CombinedReport, EdgeSession, FiredLine, HandoverSlip, IssuedInvoiceRef, PreBill,
    ReceiptCopy, ReceiptLine, ShiftReport,
};
use crate::line_notes::NoteText;
use crate::printing::blocks::{MoneyStyle, printed_totals};
use crate::printing::cash_reads::handover_slip_document;
use crate::printing::devices::{TillPrinting, guest_printer, published_printers, station_printer};
use crate::printing::documents::{
    VoidSlip, combined_shift_report_document, pre_bill_document, receipt_copy_document,
    receipt_document, shift_report_document, test_page_document, void_slip_document,
};
use crate::printing::guest::{guest_lines, portioned};
use crate::printing::language::receipt_lines_in;
use crate::printing::template::TemplatePrint;
use crate::printing::tickets::ticket_at;
use crate::printing::x_read::{XPaper, x_document};
use crate::printing::{PrintOutcome, Printers};

/// The `tracing` target this module logs under: the path it had in `pos_edge`, kept when it moved
/// into this crate so log filters and dashboards see the same target.
const LOG_TARGET: &str = "pos_edge::printing::jobs";

impl Printers {
    /// Prints the guest's receipt for a settled bill, on `till`'s receipt printer: the store's,
    /// unless the till's terminal names its own that the node lists as a printer serving no
    /// station.
    ///
    /// The buyer, where one was captured, travels with the template the receipt prints
    /// ([`TemplatePrint`], ADR-0207), if any.
    ///
    /// `job_id` is the idempotency key: pass the settle's event id and a retried settle reprints
    /// nothing. Never returns an error — a printer that is down must not roll back a bill the guest
    /// has already paid, so the outcome is reported and the caller decides what to tell the cashier.
    #[expect(
        clippy::too_many_arguments,
        reason = "the receipt's own arguments plus the till it is printed for; a struct for them \
                  would be built at one call site and taken apart here"
    )]
    pub async fn print_receipt(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        receipt_number: u64,
        lines: &[ReceiptLine],
        totals: &BillTotals,
        (buyer, template): (Option<&BuyerDetails>, Option<&TemplatePrint>),
    ) -> PrintOutcome {
        self.print_receipt_with_invoice(
            session,
            till,
            (store_id, job_id),
            (receipt_number, None),
            lines,
            totals,
            (buyer, template),
        )
        .await
    }

    /// [`Self::print_receipt`], with the e-invoice the settle issued printed under the totals: its
    /// number and the code a guest looks it up by
    /// ([ADR-0242](../../../../docs/adr/0242-a-receipt-prints-its-invoice-number-and-lookup-code.md)
    /// decision 3). The template cannot leave them out.
    pub async fn print_receipt_with_invoice(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        (store_id, job_id): (StoreId, EventId),
        (receipt_number, invoice): (u64, Option<&IssuedInvoiceRef>),
        lines: &[ReceiptLine],
        totals: &BillTotals,
        (buyer, template): (Option<&BuyerDetails>, Option<&TemplatePrint>),
    ) -> PrintOutcome {
        let device = match guest_printer(&session.devices, till) {
            Ok(device) => device,
            Err(outcome) => return outcome,
        };
        self.receipt_at(
            (session, till, device),
            (store_id, job_id),
            (receipt_number, invoice),
            lines,
            totals,
            (buyer, template),
        )
        .await
    }

    /// [`Self::print_receipt_with_invoice`] at `device`, which the caller chose.
    pub(super) async fn receipt_at(
        &self,
        (session, till, device): (&EdgeSession, &TillPrinting, &PublishedDevice),
        (store_id, job_id): (StoreId, EventId),
        (receipt_number, invoice): (u64, Option<&IssuedInvoiceRef>),
        lines: &[ReceiptLine],
        totals: &BillTotals,
        (buyer, template): (Option<&BuyerDetails>, Option<&TemplatePrint>),
    ) -> PrintOutcome {
        // The store's own identity, from the `store_profile` node the config pull applies
        // (ADR-0106). Empty until somebody fills it in, and the document is then what it was before.
        // What only the kitchen reads stays off the guest's paper (ADR-0291 decision 8).
        let lines = guest_lines(session, lines);
        let printed = TemplatePrint::rows(template, receipt_lines_in(session, till, &lines));
        let printed = portioned(session, printed);
        let totals = printed_totals(session, till, totals);
        let second = self
            .second_language_for(session, till, device, &lines, &printed, &totals)
            .filter(|_| TemplatePrint::second_language(template));
        let document = receipt_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.receipt_labels_for(session, till),
            receipt_number,
            &printed,
            &totals,
            buyer,
            second.as_ref(),
        );
        let mut document = TemplatePrint::applied(template, document);
        if let Some(invoice) = invoice {
            let labels = self.receipt_labels_for(session, till);
            with_invoice(&mut document, labels, invoice);
        }
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id,
                store_id,
                station_id: None,
                document,
            },
        )
        .await
    }

    /// Prints a copy of a settled bill's receipt on `till`'s receipt printer, as the receipt is
    /// ([ADR-0164](../../../../docs/adr/0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md)),
    /// marked as a copy with the store's local time it was printed at.
    ///
    /// The job is keyed on the copy's own event ([`ReceiptCopy::job_id`]), so a job retried after an
    /// ambiguous failure prints once and the next press, which is a new copy, prints again.
    pub async fn print_receipt_copy(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        copy: &ReceiptCopy,
        buyer: Option<&BuyerDetails>,
        template: Option<&TemplatePrint>,
    ) -> PrintOutcome {
        let device = match guest_printer(&session.devices, till) {
            Ok(device) => device,
            Err(outcome) => return outcome,
        };
        self.receipt_copy_at((session, till, device), store_id, copy, buyer, template)
            .await
    }

    /// [`Self::print_receipt_copy`] at `device`, which the caller chose.
    pub(super) async fn receipt_copy_at(
        &self,
        (session, till, device): (&EdgeSession, &TillPrinting, &PublishedDevice),
        store_id: StoreId,
        copy: &ReceiptCopy,
        buyer: Option<&BuyerDetails>,
        template: Option<&TemplatePrint>,
    ) -> PrintOutcome {
        // An instant always reads as a local time; the empty fallback is for a timestamp outside
        // what the calendar can represent, which a copy printed now cannot have.
        let reprinted = local_time(copy.reprinted_time, &session.timezone)
            .map(|time| time.to_string())
            .unwrap_or_default();
        let lines = guest_lines(session, &copy.lines);
        let printed = TemplatePrint::rows(template, receipt_lines_in(session, till, &lines));
        let printed = portioned(session, printed);
        let totals = printed_totals(session, till, &copy.totals);
        let second = self
            .second_language_for(session, till, device, &lines, &printed, &totals)
            .filter(|_| TemplatePrint::second_language(template));
        let document = receipt_copy_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.receipt_labels_for(session, till),
            (copy.receipt_number, copy.copy_number, copy.voided),
            &reprinted,
            &printed,
            &totals,
            buyer,
            second.as_ref(),
        );
        let mut document = TemplatePrint::applied(template, document);
        // The copy prints the invoice as the receipt did (ADR-0242 decision 3).
        if let Some(invoice) = &copy.invoice {
            with_invoice(
                &mut document,
                self.receipt_labels_for(session, till),
                invoice,
            );
        }
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id: copy.job_id,
                store_id,
                station_id: None,
                document,
            },
        )
        .await
    }

    /// Prints the slip of a paid bill voided whole on `till`'s receipt printer, where the receipt
    /// went (ADR-0184 decision 4), in the store's language. Keyed on the void's own event, so a
    /// job retried after an ambiguous failure prints once. Never fails the void, which has
    /// committed: the outcome is reported for the till to show.
    pub async fn print_void_slip(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        slip: &VoidSlip,
    ) -> PrintOutcome {
        let device = match guest_printer(&session.devices, till) {
            Ok(device) => device,
            Err(outcome) => return outcome,
        };
        let document = void_slip_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.receipt_labels_for(session, till),
            slip,
        );
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id,
                store_id,
                station_id: None,
                document,
            },
        )
        .await
    }

    /// Prints a pre-bill on `till`'s receipt printer — the same device its receipt goes to, since
    /// both are handed to the guest.
    ///
    /// `job_id` should be fresh for each press: a table that asks twice gets two pieces of paper, and
    /// unlike a settle there is nothing to deduplicate against.
    pub async fn print_pre_bill(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        reference: &str,
        pre_bill: &PreBill,
        template: Option<&TemplatePrint>,
    ) -> PrintOutcome {
        let device = match guest_printer(&session.devices, till) {
            Ok(device) => device,
            Err(outcome) => return outcome,
        };
        let lines = guest_lines(session, &pre_bill.lines);
        let printed = TemplatePrint::rows(template, receipt_lines_in(session, till, &lines));
        let printed = portioned(session, printed);
        let totals = printed_totals(session, till, &pre_bill.totals);
        let second = self
            .second_language_for(session, till, device, &lines, &printed, &totals)
            .filter(|_| TemplatePrint::second_language(template));
        let document = pre_bill_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.receipt_labels_for(session, till),
            reference,
            &printed,
            &totals,
            second.as_ref(),
        );
        let document = TemplatePrint::applied(template, document);
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id,
                store_id,
                station_id: None,
                document,
            },
        )
        .await
    }

    /// Prints a closed shift's report where it was closed: at the receipt printer of `till`, the
    /// till the close was made at, and at the store's for [`TillPrinting::STORE`], which is where
    /// every report printed before a till had a drawer of its own
    /// ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decision 10).
    ///
    /// Never returns an error, for the reason [`Self::print_receipt`] gives: the shift is closed
    /// whether the paper comes out or not, and the caller tells the cashier which.
    pub async fn print_shift_report(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        report: &ShiftReport,
    ) -> PrintOutcome {
        let document = shift_report_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.labels_for(session),
            report,
        );
        self.print_cash_up(session, till, store_id, job_id, document)
            .await
    }

    /// Prints the one slip for several drawers closed at once, where they were closed, as
    /// [`Self::print_shift_report`] prints one drawer's.
    pub async fn print_combined_report(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        combined: &CombinedReport,
    ) -> PrintOutcome {
        let document = combined_shift_report_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.labels_for(session),
            combined,
        );
        self.print_cash_up(session, till, store_id, job_id, document)
            .await
    }

    /// Prints a handover's slip where it was made, as [`Self::print_shift_report`] prints a close's
    /// report ([ADR-0187](../../../../docs/adr/0187-a-shift-is-handed-over-at-the-till-and-read-there.md)
    /// decision 3).
    pub async fn print_handover_slip(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        slip: &HandoverSlip,
    ) -> PrintOutcome {
        let document = handover_slip_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.labels_for(session),
            slip,
        );
        self.print_cash_up(session, till, store_id, job_id, document)
            .await
    }

    /// Prints an X where it was asked for, as [`Self::print_shift_report`] prints a close's report
    /// ([ADR-0187](../../../../docs/adr/0187-a-shift-is-handed-over-at-the-till-and-read-there.md)
    /// decision 4). Every X is its own job, `job_id`, since reading one changes nothing.
    pub async fn print_x(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        paper: XPaper<'_>,
    ) -> PrintOutcome {
        let document = x_document(
            &session.profile,
            &MoneyStyle::of(session),
            self.labels_for(session),
            &session.timezone,
            paper,
        );
        self.print_cash_up(session, till, store_id, job_id, document)
            .await
    }

    /// Sends a cash-up document to `till`'s receipt printer, the store's where it names none.
    async fn print_cash_up(
        &self,
        session: &EdgeSession,
        till: &TillPrinting,
        store_id: StoreId,
        job_id: EventId,
        document: PrintDocument,
    ) -> PrintOutcome {
        let device = match guest_printer(&session.devices, till) {
            Ok(device) => device,
            Err(outcome) => return outcome,
        };
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id,
                store_id,
                station_id: None,
                document,
            },
        )
        .await
    }

    /// Prints the kitchen ticket for `fired` at its station, or at the station plan's declared
    /// backup.
    ///
    /// The failover is the plan's (ADR-0072, ADR-0100): one hop, to the station an operator named.
    /// The ticket is in the language of the station whose printer prints it ([`ticket_at`]), the
    /// backup's on a failover, because its cooks read it.
    ///
    /// `note` is the guest note the edge holds for the line, if it still holds one (ADR-0157).
    pub async fn print_ticket(
        &self,
        session: &EdgeSession,
        store_id: StoreId,
        job_id: EventId,
        reference: &str,
        fired: &FiredLine,
        note: Option<&NoteText>,
    ) -> PrintOutcome {
        let Some((printing, device)) =
            station_printer(&session.devices, &session.stations, fired.station_id)
        else {
            tracing::info!(
                target: LOG_TARGET,
                "no printer is published for that station or its backup; the kitchen display still has the order"
            );
            return PrintOutcome::NoPrinter;
        };
        let document = ticket_at(
            session,
            self.can_rasterise(),
            printing,
            reference,
            fired,
            note,
        );
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id,
                store_id,
                station_id: Some(fired.station_id),
                document,
            },
        )
        .await
    }

    /// Prints [`test_page_document`] on the printer `device_id`, through the same dispatch a receipt
    /// takes — direct or through its agent (ADR-0112) — so a page that prints proves the path a
    /// receipt will take.
    ///
    /// [`PrintOutcome::NoPrinter`] for an id this store has not published as a printer.
    pub async fn print_test_page(
        &self,
        session: &EdgeSession,
        store_id: StoreId,
        job_id: EventId,
        device_id: DeviceId,
        printed_at: &str,
    ) -> PrintOutcome {
        let Some(device) = published_printers(&session.devices)
            .into_iter()
            .find(|device| device.device_id == device_id)
        else {
            return PrintOutcome::NoPrinter;
        };
        let document =
            test_page_document(&session.profile, device, printed_at, self.can_rasterise());
        self.dispatch(
            session,
            device,
            PrintJob {
                job_id,
                store_id,
                station_id: device.station_id,
                document,
            },
        )
        .await
    }
}

/// Puts the e-invoice's number and lookup code before the document's closing feed and cut.
fn with_invoice(
    document: &mut PrintDocument,
    labels: &crate::paper_labels::PaperLabels,
    invoice: &IssuedInvoiceRef,
) {
    let at = document
        .blocks
        .iter()
        .rposition(|block| !matches!(block, PrintBlock::Feed { .. } | PrintBlock::Cut))
        .map_or(document.blocks.len(), |last| last + 1);
    let line = |text: String| PrintBlock::Text {
        line: text,
        style: TextStyle::default(),
    };
    document.blocks.splice(
        at..at,
        [
            line(format!(
                "{}: {}",
                labels.einvoice_number,
                invoice
                    .number
                    .as_deref()
                    .unwrap_or(labels.einvoice_number_pending)
            )),
            line(format!(
                "{}: {}",
                labels.einvoice_lookup, invoice.lookup_code
            )),
        ],
    );
}

#[cfg(test)]
mod invoice_lines {
    use pos_ports::printer::{PrintBlock, PrintDocument, TextStyle};

    use super::with_invoice;
    use crate::app::IssuedInvoiceRef;
    use crate::paper_labels::VIETNAMESE;

    fn text(line: &str) -> PrintBlock {
        PrintBlock::Text {
            line: line.to_owned(),
            style: TextStyle::default(),
        }
    }

    #[test]
    fn the_invoice_is_printed_before_the_closing_feed_and_cut() {
        let mut document = PrintDocument {
            blocks: vec![
                text("TOTAL 165.000"),
                PrintBlock::Feed { lines: 3 },
                PrintBlock::Cut,
            ],
        };
        let invoice = IssuedInvoiceRef::new("1C26MAA", 42, "01KABCDEFGH0123456789XYZWQ");
        with_invoice(&mut document, &VIETNAMESE, &invoice);
        assert_eq!(
            document.blocks,
            vec![
                text("TOTAL 165.000"),
                text("Số HĐĐT: 1C26MAA/00000042"),
                text("Mã tra cứu: 56789XYZWQ"),
                PrintBlock::Feed { lines: 3 },
                PrintBlock::Cut,
            ]
        );
    }

    /// An invoice the vendor has not yet numbered prints "number pending" and its lookup code
    /// (ADR-0251 decision 2).
    #[test]
    fn an_invoice_waiting_for_the_vendors_number_prints_number_pending() {
        let mut document = PrintDocument {
            blocks: vec![text("TOTAL 165.000"), PrintBlock::Cut],
        };
        let invoice = IssuedInvoiceRef::pending("01KABCDEFGH0123456789XYZWQ");
        with_invoice(&mut document, &VIETNAMESE, &invoice);
        assert_eq!(
            document.blocks,
            vec![
                text("TOTAL 165.000"),
                text("Số HĐĐT: Chờ cấp số"),
                text("Mã tra cứu: 56789XYZWQ"),
                PrintBlock::Cut,
            ]
        );
    }
}
