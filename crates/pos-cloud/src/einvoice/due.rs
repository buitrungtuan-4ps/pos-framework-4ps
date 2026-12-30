// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Submitting what is due
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)
//! decisions 2 and 3): the half of a pass after [`super::feed`] has recorded what the stores issued.

use core::num::NonZeroUsize;
use core::time::Duration;
use std::collections::BTreeMap;

use pos_ports::fiscalization::{
    CorrectionKind, Fiscalization, InvoiceCorrection, InvoiceNumber, InvoiceRequest, IssuedInvoice,
};
use pos_ports::{PortError, PortName};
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
/// Corrections go one after another, in the order of their numbers. So do the invoices a vendor numbers, and
/// each store's new numbers are published together ([`submit_pending`]).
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
    let mut numbered = BTreeMap::new();
    loop {
        let due = submissions.due(now_ms, SUBMIT_BATCH).await?;
        if due.is_empty() {
            return Ok(report);
        }
        let mut connections: BTreeMap<Option<String>, Vec<SubmissionRow>> = BTreeMap::new();
        let (mut corrections, mut pending) = (Vec::new(), Vec::new());
        for row in due {
            if row.corrects_invoice_number.is_some() {
                corrections.push(row);
            } else if super::vendor_numbers::is_pending(&row.invoice_number) {
                pending.push(row);
            } else {
                connections
                    .entry(row.connection_id.clone())
                    .or_default()
                    .push(row);
            }
        }
        let submit = |row| submit_or_wait(submissions, provider, row, now_ms);
        let lanes = connections.into_values().map(|rows| async move {
            let mut lane = Batch::default();
            let jobs = rows.into_iter().map(submit);
            bounded(jobs, at_once, |one| lane = lane.and(one)).await;
            lane
        });
        let mut batch = Batch::default();
        bounded(lanes, CONNECTIONS_AT_ONCE, |lane| batch = batch.and(lane)).await;
        let vendor = submit_pending(
            submissions,
            numbers,
            provider,
            pending,
            &mut numbered,
            now_ms,
        );
        batch = batch.and(vendor.await);
        for row in corrections {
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
    provider: &F,
    row: SubmissionRow,
    now_ms: i64,
) -> Batch {
    let answered = match request_of(&row) {
        Some(request) => provider.issue(&request).await,
        None => Err(unreadable()),
    };
    settle_or_wait(submissions, row, answered, now_ms).await
}

/// The most invoices of one store numbered in a pass. The store's node holds its newest
/// [`VENDOR_NUMBERS_MAX`](pos_proto::einvoice::VENDOR_NUMBERS_MAX) numbers, so a store has four passes to read
/// each before a newer one takes its place.
pub const NUMBERS_A_PASS: usize = 50;

/// Asks the vendor to number each invoice in `rows`, publishes each store's new numbers once
/// ([ADR-0368](../../../../docs/adr/0368-a-version-the-cloud-wrote-by-itself-does-not-push-out-one-hq-published.md)
/// decision 4), then writes the outcomes. When a store's publish fails, all of its invoices wait and are asked
/// again, which the vendor answers with the same numbers. `numbered` counts each store's over the pass; past
/// [`NUMBERS_A_PASS`] the rest are left for the next.
async fn submit_pending<F: Fiscalization>(
    submissions: &dyn SubmissionStore,
    numbers: &dyn VendorNumbers,
    provider: &F,
    rows: Vec<SubmissionRow>,
    numbered: &mut BTreeMap<(String, String), usize>,
    now_ms: i64,
) -> Batch {
    let mut batch = Batch::default();
    let mut stores: BTreeMap<(String, String), Vec<(SubmissionRow, IssuedInvoice)>> =
        BTreeMap::new();
    for mut row in rows {
        let store = (row.tenant_id.clone(), row.store_id.clone());
        let asked = numbered.entry(store.clone()).or_default();
        if *asked >= NUMBERS_A_PASS {
            row.next_attempt_ms = now_ms.saturating_add(1);
            batch.still_due |= submissions.settle(row).await.is_err();
            continue;
        }
        *asked += 1;
        let answered = match request_of(&row) {
            Some(request) => super::vendor_numbers::number(provider, &request).await,
            None => Err(unreadable()),
        };
        match answered {
            Ok(issued) => stores.entry(store).or_default().push((row, issued)),
            refused => batch = batch.and(settle_or_wait(submissions, row, refused, now_ms).await),
        }
    }
    for (store, answered) in stores {
        let published = publish_numbers(numbers, &store, &answered).await;
        for (row, issued) in answered {
            let one = match &published {
                Ok(()) => {
                    let mut numbered = row.clone();
                    numbered.invoice_number = issued.invoice_number.as_str().to_owned();
                    settle(submissions, numbered, Ok(issued), now_ms)
                        .await
                        .map_err(|error| (row, error))
                }
                Err(error) => Err((row, error.clone())),
            };
            batch = batch.and(match one {
                Ok(done) => done,
                Err((row, error)) => wait(submissions, row, &error, now_ms).await,
            });
        }
    }
    batch
}

/// Publishes one store's new numbers on its own node.
async fn publish_numbers(
    numbers: &dyn VendorNumbers,
    (tenant, store): &(String, String),
    answered: &[(SubmissionRow, IssuedInvoice)],
) -> Result<(), FeedError> {
    let tenant = tenant.parse::<Ulid>().map(TenantId::new).map_err(text)?;
    let store = store.parse::<Ulid>().map(StoreId::new).map_err(text)?;
    let entries = answered
        .iter()
        .map(|(_row, issued)| VendorNumber {
            bill_id: issued.bill_id,
            invoice_number: VendorCode::new(issued.invoice_number.as_str()),
            authority_reference: issued.authority_reference.as_deref().map(VendorCode::new),
        })
        .collect();
    numbers.write(tenant, store, entries).await
}

/// A stored invoice this release cannot turn into a request.
fn unreadable() -> PortError {
    PortError::invalid_argument(
        PortName::Fiscalization,
        "the stored invoice could not be read back",
    )
}

/// Writes one invoice's outcome, and makes it wait when it cannot be written.
async fn settle_or_wait(
    submissions: &dyn SubmissionStore,
    row: SubmissionRow,
    answered: Result<IssuedInvoice, PortError>,
    now_ms: i64,
) -> Batch {
    match settle(submissions, row.clone(), answered, now_ms).await {
        Ok(done) => done,
        Err(error) => wait(submissions, row, &error, now_ms).await,
    }
}

/// Makes an invoice whose outcome could not be written wait, as one the provider did not answer.
async fn wait(
    submissions: &dyn SubmissionStore,
    row: SubmissionRow,
    error: &FeedError,
    now_ms: i64,
) -> Batch {
    let mut one = Batch::default();
    one.report.unwritten = 1;
    let invoice_id = row.invoice_id.clone();
    tracing::warn!(%error, %invoice_id, "an e-invoice's outcome could not be written; it is asked again later");
    if let Err(error) = submissions.settle(waiting(row, now_ms)).await {
        tracing::warn!(%error, %invoice_id, "an e-invoice could not be made to wait");
        one.still_due = true;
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

/// Writes what the provider answered for one invoice.
async fn settle(
    submissions: &dyn SubmissionStore,
    mut row: SubmissionRow,
    answered: Result<IssuedInvoice, PortError>,
    now_ms: i64,
) -> Result<Batch, FeedError> {
    let mut one = Batch::default();
    row.updated_at_ms = now_ms;
    match answered {
        Ok(issued) => {
            STATE_SUBMITTED.clone_into(&mut row.state);
            row.authority_reference = issued.authority_reference.map(String::from);
            one.report.submitted = 1;
        }
        Err(error) if retryable(error.status()) => {
            row = waiting(row, now_ms);
            one.report.retrying = 1;
        }
        Err(error) => {
            row.failed_attempts = row.failed_attempts.saturating_add(1);
            STATE_REJECTED.clone_into(&mut row.state);
            row.refusal = Some(error.to_string());
            one.report.rejected = 1;
        }
    }
    submissions.settle(row).await?;
    Ok(one)
}
