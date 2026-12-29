// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Submitting what is due
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)
//! decisions 2 and 3): the half of a pass after [`super::feed`] has recorded what the stores issued.

use core::num::NonZeroUsize;
use core::time::Duration;
use std::collections::BTreeMap;

use pos_ports::fiscalization::{
    CorrectionKind, Fiscalization, InvoiceCorrection, InvoiceNumber, InvoiceRequest,
};
use pos_proto::einvoice::{VendorCode, VendorNumber};
use pos_proto::ids::{BillId, StoreId, TenantId};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::time::CalendarDate;
use pos_proto::ulid::Ulid;
use store_postgres::SubmissionRow;

use super::feed::{
    FeedError, STATE_REJECTED, STATE_RETRYING, STATE_SUBMITTED, SubmissionStore, text,
};
use super::submitter::{retry_wait_seconds, retryable};
use super::vendor_numbers::VendorNumbers;
use crate::bounded::bounded;

/// Invoices submitted between two reads of what is due.
pub const SUBMIT_BATCH: i64 = 200;
/// How long one tick submits before the stores' logs are read again.
pub const SUBMIT_BUDGET: Duration = Duration::from_secs(300);
/// E-invoice connections submitted through at once.
const CONNECTIONS_AT_ONCE: NonZeroUsize = NonZeroUsize::new(8).unwrap();

fn parse_date(text: &str) -> Option<CalendarDate> {
    let mut parts = text.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    CalendarDate::from_ymd(year, month, day).ok()
}

/// The request a stored submission makes: the store's own number, no lines and no buyer. The
/// cloud holds neither until a vendor's field set is chosen (ADR-0225 R11, to be confirmed).
fn request_of(row: &SubmissionRow) -> Option<InvoiceRequest> {
    let bill = row.bill_id.parse::<Ulid>().ok().map(BillId::new)?;
    let store = row.store_id.parse::<Ulid>().ok().map(StoreId::new)?;
    let currency = CurrencyCode::parse(&row.currency).ok()?;
    let correction = row
        .corrects_invoice_number
        .as_ref()
        .map(|corrected| InvoiceCorrection {
            kind: if row.kind == "REPLACEMENT" {
                CorrectionKind::Replacement
            } else {
                CorrectionKind::Adjustment
            },
            corrects: InvoiceNumber::new(corrected.as_str()),
        });
    Some(InvoiceRequest {
        bill_id: bill,
        store_id: store,
        issued_on: parse_date(&row.issued_on)?,
        buyer: None,
        lines: Vec::new(),
        total: Money::new(currency, row.total_minor),
        // A pending invoice is submitted with no number, so the provider takes its own (ADR-0251).
        issued_number: (!super::vendor_numbers::is_pending(&row.invoice_number))
            .then(|| InvoiceNumber::new(row.invoice_number.as_str())),
        correction,
    })
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubmitReport {
    /// Accepted.
    pub submitted: u32,
    /// Refused.
    pub rejected: u32,
    /// Failed for now.
    pub retrying: u32,
    /// Answered by the provider, and the answer could not be written; asked again later.
    pub unwritten: u32,
    /// Stores whose log could not be read this pass.
    pub stores_failed: u32,
}

impl SubmitReport {
    /// This report and `other`'s together.
    fn and(self, other: Self) -> Self {
        Self {
            submitted: self.submitted.saturating_add(other.submitted),
            rejected: self.rejected.saturating_add(other.rejected),
            retrying: self.retrying.saturating_add(other.retrying),
            unwritten: self.unwritten.saturating_add(other.unwritten),
            stores_failed: self.stores_failed.saturating_add(other.stores_failed),
        }
    }
}

/// Submits what is due, a batch at a time, until nothing is or [`SUBMIT_BUDGET`] is spent, and writes each
/// outcome: `at_once` invoices of one e-invoice connection together, and the connections beside each other.
/// An invoice whose outcome cannot be written waits like one the provider did not answer, so it never holds
/// up the rest.
///
/// A correction, and an invoice the vendor numbers, go one after another: corrections in the order of their
/// numbers, and each number is published on its store's node.
///
/// # Errors
///
/// The due invoices could not be read.
pub async fn submit_due<F: Fiscalization>(
    submissions: &dyn SubmissionStore,
    numbers: &dyn VendorNumbers,
    provider: &F,
    now_ms: i64,
    at_once: NonZeroUsize,
) -> Result<SubmitReport, FeedError> {
    let until = tokio::time::Instant::now() + SUBMIT_BUDGET;
    let mut report = SubmitReport::default();
    loop {
        let due = submissions.due(now_ms, SUBMIT_BATCH).await?;
        if due.is_empty() {
            return Ok(report);
        }
        let mut connections: BTreeMap<Option<String>, Vec<SubmissionRow>> = BTreeMap::new();
        let mut in_turn = Vec::new();
        for row in due {
            if row.corrects_invoice_number.is_some()
                || super::vendor_numbers::is_pending(&row.invoice_number)
            {
                in_turn.push(row);
            } else {
                connections
                    .entry(row.connection_id.clone())
                    .or_default()
                    .push(row);
            }
        }
        let submit = |row| submit_or_wait(submissions, numbers, provider, row, now_ms);
        let lanes = connections.into_values().map(|rows| async move {
            let mut lane = Batch::default();
            let jobs = rows.into_iter().map(submit);
            bounded(jobs, at_once, |one| lane = lane.and(one)).await;
            lane
        });
        let mut batch = Batch::default();
        bounded(lanes, CONNECTIONS_AT_ONCE, |lane| batch = batch.and(lane)).await;
        for row in in_turn {
            batch = batch.and(submit(row).await);
        }
        report = report.and(batch.report);
        // One that could not even be made to wait is still due, and would be read again at once.
        if batch.still_due || tokio::time::Instant::now() >= until {
            return Ok(report);
        }
    }
}

/// What submitting one or more invoices did.
#[derive(Debug, Clone, Copy, Default)]
struct Batch {
    report: SubmitReport,
    /// One could be neither settled nor made to wait.
    still_due: bool,
}

impl Batch {
    fn and(self, other: Self) -> Self {
        Self {
            report: self.report.and(other.report),
            still_due: self.still_due || other.still_due,
        }
    }
}

/// Submits one invoice, and makes it wait when its outcome cannot be written.
async fn submit_or_wait<F: Fiscalization>(
    submissions: &dyn SubmissionStore,
    numbers: &dyn VendorNumbers,
    provider: &F,
    row: SubmissionRow,
    now_ms: i64,
) -> Batch {
    let mut one = Batch::default();
    match submit_one(submissions, numbers, provider, row.clone(), now_ms).await {
        Ok(STATE_SUBMITTED) => one.report.submitted = 1,
        Ok(STATE_REJECTED) => one.report.rejected = 1,
        Ok(_) => one.report.retrying = 1,
        Err(error) => {
            tracing::warn!(%error, invoice_id = %row.invoice_id, "an e-invoice's outcome could not be written; it is asked again later");
            one.report.unwritten = 1;
            let invoice_id = row.invoice_id.clone();
            if let Err(error) = submissions.settle(waiting(row, now_ms)).await {
                tracing::warn!(%error, %invoice_id, "an e-invoice could not be made to wait");
                one.still_due = true;
            }
        }
    }
    one
}

/// `row` after one more failure that may pass: due again after [`retry_wait_seconds`].
fn waiting(mut row: SubmissionRow, now_ms: i64) -> SubmissionRow {
    row.failed_attempts = row.failed_attempts.saturating_add(1);
    let wait = retry_wait_seconds(u32::try_from(row.failed_attempts).unwrap_or(0));
    STATE_RETRYING.clone_into(&mut row.state);
    row.next_attempt_ms = now_ms.saturating_add(wait.saturating_mul(1_000));
    row.updated_at_ms = now_ms;
    row
}

/// Submits one invoice and writes its outcome, answering the state it is now in.
async fn submit_one<F: Fiscalization>(
    submissions: &dyn SubmissionStore,
    numbers: &dyn VendorNumbers,
    provider: &F,
    mut row: SubmissionRow,
    now_ms: i64,
) -> Result<&'static str, FeedError> {
    row.updated_at_ms = now_ms;
    let Some(request) = request_of(&row) else {
        STATE_REJECTED.clone_into(&mut row.state);
        row.refusal = Some("the stored invoice could not be read back".to_owned());
        submissions.settle(row).await?;
        return Ok(STATE_REJECTED);
    };
    let pending = request.issued_number.is_none();
    let answered = if pending {
        super::vendor_numbers::number(provider, &request).await
    } else {
        provider.issue(&request).await
    };
    let state = match answered {
        Ok(issued) => {
            if pending {
                learn_number(numbers, &mut row, &issued).await?;
            }
            STATE_SUBMITTED.clone_into(&mut row.state);
            row.authority_reference = issued.authority_reference.map(String::from);
            STATE_SUBMITTED
        }
        Err(error) if retryable(error.status()) => {
            row = waiting(row, now_ms);
            STATE_RETRYING
        }
        Err(error) => {
            row.failed_attempts = row.failed_attempts.saturating_add(1);
            STATE_REJECTED.clone_into(&mut row.state);
            row.refusal = Some(error.to_string());
            STATE_REJECTED
        }
    };
    submissions.settle(row).await?;
    Ok(state)
}

/// Writes the number the vendor gave a pending invoice on the store's node and onto its row. Written
/// to the node first: a publish that fails leaves the row pending, and the next pass asks again,
/// which the provider answers with the same number (one bill, one number).
async fn learn_number(
    numbers: &dyn VendorNumbers,
    row: &mut SubmissionRow,
    issued: &pos_ports::fiscalization::IssuedInvoice,
) -> Result<(), FeedError> {
    let tenant = row
        .tenant_id
        .parse::<Ulid>()
        .map(TenantId::new)
        .map_err(text)?;
    let store = row
        .store_id
        .parse::<Ulid>()
        .map(StoreId::new)
        .map_err(text)?;
    let bill_id = row.bill_id.parse::<Ulid>().map(BillId::new).map_err(text)?;
    let entry = VendorNumber {
        bill_id,
        invoice_number: VendorCode::new(issued.invoice_number.as_str()),
        authority_reference: issued.authority_reference.as_deref().map(VendorCode::new),
    };
    numbers.write(tenant, store, entry).await?;
    issued
        .invoice_number
        .as_str()
        .clone_into(&mut row.invoice_number);
    Ok(())
}
