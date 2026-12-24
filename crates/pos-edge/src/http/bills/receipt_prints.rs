// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A settle's receipt as the store's print bindings plan it, and what the answer says of each
//! paper ([ADR-0297](../../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)).

use std::sync::Arc;

use serde::Serialize;

use pos_ports::event_store::EventStore;
use pos_ports::subject_store::SubjectStore;
use pos_proto::ClockSource;
use pos_proto::ids::{DeviceId, EventId};

use super::BillResponse;
use crate::app::{BillView, BuyerDetails, Edge, PrintedObjects};
use crate::clock::SystemClock;
use crate::printing::{PlannedOutcome, PrintOutcome, Printers, SettledReceipt};

/// One paper of a settle's receipt, as the store's print bindings planned it (ADR-0297).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct ReceiptPaper {
    /// The binding it came from; absent for the receipt the store always printed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    binding_id: Option<String>,
    /// Which copy of that binding, counted from 1.
    copy: u8,
    /// What came of it, as `receipt_print` says it.
    print: &'static str,
}

impl BillResponse {
    /// Records what came of a settle's receipt: the original's outcome in `receipt_print`, and
    /// every paper in `receipt_prints` where the bindings printed more than the one receipt.
    pub(crate) fn record_receipt_prints(&mut self, papers: &[PlannedOutcome]) {
        let first = papers
            .first()
            .map_or(PrintOutcome::NoPrinter, |paper| paper.outcome);
        self.receipt_print = Some(first.as_wire().to_owned());
        let only_the_receipt =
            papers.len() == 1 && papers.iter().all(|paper| paper.binding_id.is_none());
        if !only_the_receipt {
            self.receipt_prints = papers
                .iter()
                .map(|paper| ReceiptPaper {
                    binding_id: paper.binding_id.clone(),
                    copy: paper.copy,
                    print: paper.outcome.as_wire(),
                })
                .collect();
        }
    }
}

/// Runs the receipt effect at the printer of the till `device` is, as the store's print bindings
/// plan it (ADR-0297), and says what came of each paper: with no binding, the one receipt.
///
/// A composition with no dispatcher layered in — the fakes-backed example, a route test that does not
/// care — reports `NO_PRINTER`, which is the truth for it: there is nothing to print on.
pub(crate) async fn print_receipt_for<S>(
    printers: Option<&Arc<Printers>>,
    edge: &Arc<Edge<S>>,
    device: DeviceId,
    view: &BillView,
    buyer: Option<&BuyerDetails>,
) -> Vec<PlannedOutcome>
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
{
    let (Some(printers), Some(receipt_number), Some(totals)) =
        (printers, view.receipt_number, view.totals.as_ref())
    else {
        return vec![PlannedOutcome {
            binding_id: None,
            copy: 1,
            outcome: PrintOutcome::NoPrinter,
        }];
    };
    // The till's own receipt printer and languages, where its terminal names them (ADR-0160
    // decision 4). The drawer above is the store's unless the store keeps a drawer per till.
    let session = edge.session();
    let till = printers.till_for(&session, device).await;
    let template = printers
        .bill_template(edge, (&session, &till), view.bill_id, buyer.is_some(), None)
        .await;
    // A configured copy prints no personal value (ADR-0297 decision 3).
    let copy_template = printers
        .bill_template(edge, (&session, &till), view.bill_id, false, None)
        .await;
    let receipt = SettledReceipt {
        store_id: edge.store_id(),
        bill_id: view.bill_id,
        // The bill's own id as the idempotency key: a settle retried after an ambiguous failure
        // reuses it and the adapter prints once, which is the same promise the receipt number
        // itself makes (ADR-0025). A configured copy's key derives from it.
        job_id: EventId::new(view.bill_id.as_ulid()),
        receipt: (receipt_number, view.invoice.as_ref()),
        lines: &view.lines,
        totals,
        buyer,
        templates: (template.as_ref(), copy_template.as_ref()),
        channel: edge.printed_channel(PrintedObjects::Bill(view.bill_id)),
        printed_time: SystemClock.now(),
    };
    printers
        .print_planned_receipts(&session, &till, &receipt)
        .await
}
