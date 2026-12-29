// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The submitter, fed from the event log and kept in a table
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)).
//!
//! Each tick reads every active store's log after the cursor it keeps, records each
//! `fiscal.invoice.issued` once as `PENDING`, corrects the invoice of each `billing.bill.voided` bill
//! that has one ([`super::corrections`], ADR-0245) and queues each correction request for HQ
//! ([`super::requests`], ADR-0250), then submits a bounded page of due invoices through
//! the provider with #1350's retry rule ([`super::submitter`]): a failure that may pass is retried
//! with a doubling wait, a refusal stops. Nothing personal is kept: the buyer is a subject id.

use core::future::Future;
use core::num::NonZeroU32;
use core::pin::Pin;
use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use pos_ports::event_store::{EventStore, LogPosition};
use pos_ports::fiscalization::{
    CorrectionKind, Fiscalization, InvoiceCorrection, InvoiceNumber, InvoiceRequest,
};
use pos_proto::determinism::ClockSource;
use pos_proto::einvoice::{EInvoiceKind, VendorCode, VendorNumber};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    BillingBillVoided, EventType, FiscalCorrectionRequested, FiscalInvoiceIssued,
};
use pos_proto::ids::{BillId, EventId, StoreId, TenantId};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::time::{CalendarDate, Timestamp};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::{Open, WireEnum as _};
use store_postgres::{RecordOutcome, SubmissionRow};

use super::corrections::{Corrector, apply_held_void, correct_voided_bill};
use super::submitter::{retry_wait_seconds, retryable};
use super::vendor_numbers::VendorNumbers;
use crate::dashboard::projector::StoreCatalog;
use crate::health::{EINVOICE_SUBMITTER, TaskHealthStore, tick_detail};

/// Events one page reads from a store's log.
pub const PAGE: u32 = 500;
/// Pages one tick reads from one store, so a store far behind cannot starve the rest.
pub const PAGES_PER_TICK: u32 = 20;
/// Invoices one tick submits.
pub const SUBMIT_PER_TICK: i64 = 200;
/// Invoices one list read returns.
pub const LIST_LIMIT: i64 = 1_000;
/// How often the loop ticks.
pub const INTERVAL: Duration = Duration::from_secs(30);

/// A store's failure, as text for the log.
pub type FeedError = String;
/// What a store call returns.
pub type FeedFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, FeedError>> + Send + 'a>>;

/// The submissions and the feed's cursors: a table in `store-postgres`, or
/// [`InMemorySubmissions`] in tests.
pub trait SubmissionStore: Send + Sync + core::fmt::Debug {
    /// Where the last event of the store's log the feed has read stands.
    fn cursor(&self, tenant: TenantId, store: StoreId) -> FeedFuture<'_, Option<LogPosition>>;
    /// Moves the store's cursor.
    fn advance(&self, tenant: TenantId, store: StoreId, last: LogPosition) -> FeedFuture<'_, ()>;
    /// Records a submission unless its invoice is recorded or another holds its number.
    fn record(&self, row: SubmissionRow) -> FeedFuture<'_, RecordOutcome>;
    /// Up to `limit` due submissions across the fleet.
    fn due(&self, now_ms: i64, limit: i64) -> FeedFuture<'_, Vec<SubmissionRow>>;
    /// Writes a submission's outcome.
    fn settle(&self, row: SubmissionRow) -> FeedFuture<'_, ()>;
    /// A tenant's submissions, newest first.
    fn list(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        unsubmitted_only: bool,
    ) -> FeedFuture<'_, Vec<SubmissionRow>>;
    /// One submission.
    fn get(&self, tenant: TenantId, invoice_id: Ulid) -> FeedFuture<'_, Option<SubmissionRow>>;
    /// The highest number the tenant recorded under `symbol`.
    fn last_number(&self, tenant: TenantId, symbol: String) -> FeedFuture<'_, Option<String>>;
    /// The corrections recorded against the invoice numbered `number`, oldest first: by when they were
    /// recorded, then by number, which a correction symbol gives in order.
    fn corrections_of(
        &self,
        tenant: TenantId,
        number: String,
    ) -> FeedFuture<'_, Vec<SubmissionRow>>;
    /// The original invoice the store issued for the bill, if any (ADR-0245).
    fn original_for_bill(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<SubmissionRow>>;
}

fn text<E: core::fmt::Display>(error: E) -> FeedError {
    error.to_string()
}

impl SubmissionStore for store_postgres::PostgresEInvoiceSubmissions {
    fn cursor(&self, tenant: TenantId, store: StoreId) -> FeedFuture<'_, Option<LogPosition>> {
        Box::pin(async move {
            Self::cursor(self, &tenant.to_string(), &store.to_string())
                .await
                .map_err(text)
        })
    }

    fn advance(&self, tenant: TenantId, store: StoreId, last: LogPosition) -> FeedFuture<'_, ()> {
        Box::pin(async move {
            Self::advance(self, &tenant.to_string(), &store.to_string(), last)
                .await
                .map_err(text)
        })
    }

    fn record(&self, row: SubmissionRow) -> FeedFuture<'_, RecordOutcome> {
        Box::pin(async move { Self::record(self, &row).await.map_err(text) })
    }

    fn due(&self, now_ms: i64, limit: i64) -> FeedFuture<'_, Vec<SubmissionRow>> {
        Box::pin(async move { Self::due(self, now_ms, limit).await.map_err(text) })
    }

    fn settle(&self, row: SubmissionRow) -> FeedFuture<'_, ()> {
        Box::pin(async move { Self::settle(self, &row).await.map_err(text) })
    }

    fn list(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        unsubmitted_only: bool,
    ) -> FeedFuture<'_, Vec<SubmissionRow>> {
        Box::pin(async move {
            let store = store.map(|store| store.to_string());
            Self::list(
                self,
                &tenant.to_string(),
                store.as_deref(),
                unsubmitted_only,
                LIST_LIMIT,
            )
            .await
            .map_err(text)
        })
    }

    fn get(&self, tenant: TenantId, invoice_id: Ulid) -> FeedFuture<'_, Option<SubmissionRow>> {
        Box::pin(async move {
            Self::get(self, &tenant.to_string(), &invoice_id.to_string())
                .await
                .map_err(text)
        })
    }

    fn last_number(&self, tenant: TenantId, symbol: String) -> FeedFuture<'_, Option<String>> {
        Box::pin(async move {
            Self::last_number(self, &tenant.to_string(), &symbol)
                .await
                .map_err(text)
        })
    }

    fn corrections_of(
        &self,
        tenant: TenantId,
        number: String,
    ) -> FeedFuture<'_, Vec<SubmissionRow>> {
        Box::pin(async move {
            Self::corrections_of(self, &tenant.to_string(), &number)
                .await
                .map_err(text)
        })
    }

    fn original_for_bill(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<SubmissionRow>> {
        Box::pin(async move {
            Self::original_for_bill(self, &tenant.to_string(), &store.to_string(), &bill_id)
                .await
                .map_err(text)
        })
    }
}

/// The in-memory rows, by tenant and invoice id.
type Rows = BTreeMap<(String, String), SubmissionRow>;

/// The most submissions [`InMemorySubmissions`] holds.
pub const IN_MEMORY_LIMIT: usize = 10_000;

/// Submissions in memory, bounded at [`IN_MEMORY_LIMIT`], for tests.
#[derive(Debug, Clone, Default)]
pub struct InMemorySubmissions {
    rows: Arc<Mutex<Rows>>,
    cursors: Arc<Mutex<BTreeMap<(TenantId, StoreId), LogPosition>>>,
}

impl InMemorySubmissions {
    fn rows(&self) -> Result<std::sync::MutexGuard<'_, Rows>, FeedError> {
        self.rows.lock().map_err(|_| "poisoned".to_owned())
    }
}

impl SubmissionStore for InMemorySubmissions {
    fn cursor(&self, tenant: TenantId, store: StoreId) -> FeedFuture<'_, Option<LogPosition>> {
        let last = self
            .cursors
            .lock()
            .map(|cursors| cursors.get(&(tenant, store)).copied())
            .map_err(|_| "poisoned".to_owned());
        Box::pin(async move { last })
    }

    fn advance(&self, tenant: TenantId, store: StoreId, last: LogPosition) -> FeedFuture<'_, ()> {
        let done = self
            .cursors
            .lock()
            .map(|mut cursors| {
                cursors.insert((tenant, store), last);
            })
            .map_err(|_| "poisoned".to_owned());
        Box::pin(async move { done })
    }

    fn record(&self, row: SubmissionRow) -> FeedFuture<'_, RecordOutcome> {
        let done = self.rows().and_then(|mut rows| {
            let key = (row.tenant_id.clone(), row.invoice_id.clone());
            if rows.contains_key(&key) {
                return Ok(RecordOutcome::Known);
            }
            let taken = |held: &SubmissionRow| {
                held.tenant_id == row.tenant_id && held.invoice_number == row.invoice_number
            };
            if rows.values().any(taken) {
                return Ok(RecordOutcome::NumberTaken);
            }
            if rows.len() >= IN_MEMORY_LIMIT {
                return Err("full".to_owned());
            }
            rows.insert(key, row);
            Ok(RecordOutcome::New)
        });
        Box::pin(async move { done })
    }

    fn due(&self, now_ms: i64, limit: i64) -> FeedFuture<'_, Vec<SubmissionRow>> {
        let due = self.rows().map(|rows| {
            let mut due: Vec<SubmissionRow> = rows
                .values()
                .filter(|row| is_open(&row.state) && row.next_attempt_ms <= now_ms)
                .cloned()
                .collect();
            due.sort_by(|a, b| {
                (a.next_attempt_ms, &a.invoice_id).cmp(&(b.next_attempt_ms, &b.invoice_id))
            });
            due.truncate(usize::try_from(limit).unwrap_or(0));
            due
        });
        Box::pin(async move { due })
    }

    fn settle(&self, row: SubmissionRow) -> FeedFuture<'_, ()> {
        let done = self.rows().map(|mut rows| {
            rows.insert((row.tenant_id.clone(), row.invoice_id.clone()), row);
        });
        Box::pin(async move { done })
    }

    fn list(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        unsubmitted_only: bool,
    ) -> FeedFuture<'_, Vec<SubmissionRow>> {
        let (tenant, store) = (tenant.to_string(), store.map(|store| store.to_string()));
        let list = self.rows().map(|rows| {
            let mut list: Vec<SubmissionRow> = rows
                .values()
                .filter(|row| row.tenant_id == tenant)
                .filter(|row| store.as_ref().is_none_or(|store| row.store_id == *store))
                .filter(|row| !unsubmitted_only || row.state != STATE_SUBMITTED)
                .cloned()
                .collect();
            list.sort_by(|a, b| {
                (b.recorded_at_ms, &b.invoice_id).cmp(&(a.recorded_at_ms, &a.invoice_id))
            });
            list
        });
        Box::pin(async move { list })
    }

    fn get(&self, tenant: TenantId, invoice_id: Ulid) -> FeedFuture<'_, Option<SubmissionRow>> {
        let row = self.rows().map(|rows| {
            rows.get(&(tenant.to_string(), invoice_id.to_string()))
                .cloned()
        });
        Box::pin(async move { row })
    }

    fn last_number(&self, tenant: TenantId, symbol: String) -> FeedFuture<'_, Option<String>> {
        let (tenant, prefix) = (tenant.to_string(), format!("{symbol}/"));
        let last = self.rows().map(|rows| {
            rows.values()
                .filter(|row| row.tenant_id == tenant && row.invoice_number.starts_with(&prefix))
                .map(|row| row.invoice_number.clone())
                .max()
        });
        Box::pin(async move { last })
    }

    fn corrections_of(
        &self,
        tenant: TenantId,
        number: String,
    ) -> FeedFuture<'_, Vec<SubmissionRow>> {
        let tenant = tenant.to_string();
        let found = self.rows().map(|rows| {
            let mut found: Vec<SubmissionRow> = rows
                .values()
                .filter(|row| {
                    row.tenant_id == tenant
                        && row.corrects_invoice_number.as_deref() == Some(number.as_str())
                })
                .cloned()
                .collect();
            found.sort_by(|a, b| {
                (a.recorded_at_ms, &a.invoice_number).cmp(&(b.recorded_at_ms, &b.invoice_number))
            });
            found
        });
        Box::pin(async move { found })
    }

    fn original_for_bill(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<SubmissionRow>> {
        let (tenant, store) = (tenant.to_string(), store.to_string());
        let found = self.rows().map(|rows| {
            rows.values()
                .filter(|row| {
                    row.tenant_id == tenant
                        && row.store_id == store
                        && row.bill_id == bill_id
                        && row.corrects_invoice_number.is_none()
                })
                .min_by_key(|row| row.recorded_at_ms)
                .cloned()
        });
        Box::pin(async move { found })
    }
}

/// Waiting for its first attempt.
pub const STATE_PENDING: &str = "PENDING";
/// Failed for a reason that may pass.
pub const STATE_RETRYING: &str = "RETRYING";
/// The provider has it.
pub const STATE_SUBMITTED: &str = "SUBMITTED";
/// The provider refused it.
pub const STATE_REJECTED: &str = "REJECTED";

fn is_open(state: &str) -> bool {
    state == STATE_PENDING || state == STATE_RETRYING
}

/// `YYYY-MM-DD`.
#[must_use]
pub fn date_text(date: CalendarDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

fn parse_date(text: &str) -> Option<CalendarDate> {
    let mut parts = text.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    CalendarDate::from_ymd(year, month, day).ok()
}

/// The row a `fiscal.invoice.issued` records, `PENDING` and due at once.
#[must_use]
pub fn issued_row(
    tenant: TenantId,
    store: StoreId,
    event_id: EventId,
    issued: &FiscalInvoiceIssued,
    now_ms: i64,
) -> SubmissionRow {
    let invoice = &issued.invoice;
    SubmissionRow {
        tenant_id: tenant.to_string(),
        invoice_id: event_id.to_string(),
        store_id: store.to_string(),
        bill_id: issued.bill_id.to_string(),
        // An invoice issued "number pending" holds a placeholder until the vendor numbers it
        // (ADR-0251 decision 3).
        invoice_number: if invoice.number_pending() {
            super::vendor_numbers::pending_number(event_id)
        } else {
            format!(
                "{}/{:08}",
                invoice.invoice_symbol.as_str(),
                invoice.invoice_sequence
            )
        },
        kind: invoice
            .kind
            .known()
            .as_wire()
            .trim_start_matches("EINVOICE_KIND_")
            .to_owned(),
        issued_on: date_text(invoice.issued_on),
        total_minor: invoice.total.amount_minor,
        currency: invoice.total.currency_code.as_str().to_owned(),
        buyer_subject_id: invoice.buyer_subject_id.map(|subject| subject.to_string()),
        connection_id: invoice.connection_id.map(|id| id.to_string()),
        corrects_invoice_number: None,
        state: STATE_PENDING.to_owned(),
        failed_attempts: 0,
        next_attempt_ms: now_ms,
        authority_reference: None,
        refusal: None,
        recorded_at_ms: now_ms,
        updated_at_ms: now_ms,
    }
}

/// What stands before the number of an invoice that repeats one the tenant already used. The event's id
/// follows it, so the row has a number of its own and is never mistaken for the invoice that holds it.
pub const TAKEN_PREFIX: &str = "TAKEN/";

/// Whether a recorded number is one another invoice already held.
#[must_use]
pub fn is_taken(number: &str) -> bool {
    number.starts_with(TAKEN_PREFIX)
}

/// `row` kept as refused, because another invoice of the tenant holds its number: HQ reads it, the overdue
/// alert counts it, and the provider never gets one number twice.
fn number_taken(row: SubmissionRow) -> SubmissionRow {
    SubmissionRow {
        invoice_number: format!("{TAKEN_PREFIX}{}/{}", row.invoice_number, row.invoice_id),
        state: STATE_REJECTED.to_owned(),
        refusal: Some(format!(
            "another invoice already has the number {}",
            row.invoice_number
        )),
        ..row
    }
}

/// Reads one store's log after its cursor, in the order the events arrived, records each issued invoice
/// and the correction of each voided bill's invoice, and moves the cursor. Returns how many invoices were
/// new.
///
/// # Errors
///
/// The log or the table could not be read or written; the cursor stays where it was.
pub async fn feed_store<E: EventStore>(
    events: &E,
    submissions: &dyn SubmissionStore,
    corrector: &Corrector,
    tenant: TenantId,
    store: StoreId,
    now_ms: i64,
) -> Result<u32, FeedError> {
    let page = NonZeroU32::new(PAGE).ok_or("page")?;
    let feed = Feed {
        submissions,
        corrector,
        tenant,
        store,
        now: Timestamp::from_milliseconds_since_epoch(now_ms).map_err(text)?,
    };
    let mut cursor = submissions.cursor(tenant, store).await?;
    let mut recorded = 0_u32;
    for _ in 0..PAGES_PER_TICK {
        let read = events
            .read_committed(store, cursor, page)
            .await
            .map_err(text)?;
        let Some(last) = read.last().map(|event| event.position) else {
            break;
        };
        for event in &read {
            recorded = recorded.saturating_add(feed.take(&event.envelope).await?);
        }
        submissions.advance(tenant, store, last).await?;
        cursor = Some(last);
        if read.len() < PAGE as usize {
            break;
        }
    }
    Ok(recorded)
}

/// One store's pass over its log.
struct Feed<'a> {
    submissions: &'a dyn SubmissionStore,
    corrector: &'a Corrector,
    tenant: TenantId,
    store: StoreId,
    now: Timestamp,
}

impl Feed<'_> {
    /// Takes one event, answering how many invoices it recorded. Taken twice, it records them once.
    async fn take(&self, event: &EventEnvelope<RawPayload>) -> Result<u32, FeedError> {
        match event.event_type.known() {
            Some(EventType::FiscalCorrectionRequested) => {
                if let Ok(asked) = event.data.decode::<FiscalCorrectionRequested>() {
                    let row = super::requests::requested_row(self.tenant, event, &asked.request);
                    self.corrector.requests.record(row).await?;
                }
                Ok(0)
            }
            Some(EventType::BillingBillVoided) => match event.data.decode() {
                Ok(voided) => self.void(event.event_id, &voided).await,
                Err(_) => Ok(0),
            },
            Some(EventType::FiscalInvoiceIssued) => {
                let Ok(issued) = event.data.decode() else {
                    tracing::warn!(store = %self.store, event_id = %event.event_id, "an issued invoice did not decode; it is not submitted");
                    return Ok(0);
                };
                self.issue(event.event_id, &issued).await
            }
            _ => Ok(0),
        }
    }

    /// Records the correction of a voided bill's invoice.
    async fn void(&self, event_id: EventId, voided: &BillingBillVoided) -> Result<u32, FeedError> {
        // The kind the store applied, where its edge wrote one (ADR-0256).
        let applied = voided
            .correction_kind
            .as_ref()
            .map(Open::known)
            .filter(|kind| matches!(kind, EInvoiceKind::Adjustment | EInvoiceKind::Replacement));
        correct_voided_bill(
            self.corrector,
            self.submissions,
            self.tenant,
            self.store,
            voided.bill_id.to_string(),
            (event_id.as_ulid(), applied),
            self.now,
        )
        .await
        .map(u32::from)
    }

    /// Records an issued invoice, and its correction where the bill's void arrived first.
    async fn issue(
        &self,
        event_id: EventId,
        issued: &FiscalInvoiceIssued,
    ) -> Result<u32, FeedError> {
        let now_ms = self.now.as_milliseconds_since_epoch();
        let row = issued_row(self.tenant, self.store, event_id, issued, now_ms);
        let new = match self.submissions.record(row.clone()).await? {
            RecordOutcome::NumberTaken => {
                tracing::error!(store = %self.store, %event_id, number = %row.invoice_number, "an issued invoice repeats a number the tenant already used; it is not submitted");
                self.submissions.record(number_taken(row)).await?
            }
            outcome => outcome,
        } == RecordOutcome::New;
        // Asked even when the invoice was recorded before: a pass that failed between the two is read
        // again.
        let corrected = apply_held_void(
            self.corrector,
            self.submissions,
            self.tenant,
            self.store,
            issued.bill_id.to_string(),
            self.now,
        )
        .await?;
        Ok(u32::from(new).saturating_add(u32::from(corrected)))
    }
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

/// Submits every due invoice once, at most [`SUBMIT_PER_TICK`], and writes each outcome. An invoice whose
/// outcome cannot be written waits like one the provider did not answer, so it never holds up the rest.
///
/// # Errors
///
/// The due invoices could not be read.
pub async fn submit_due<F: Fiscalization>(
    submissions: &dyn SubmissionStore,
    numbers: &dyn VendorNumbers,
    provider: &F,
    now_ms: i64,
) -> Result<SubmitReport, FeedError> {
    let mut report = SubmitReport::default();
    for row in submissions.due(now_ms, SUBMIT_PER_TICK).await? {
        let count = match submit_one(submissions, numbers, provider, row.clone(), now_ms).await {
            Ok(STATE_SUBMITTED) => &mut report.submitted,
            Ok(STATE_REJECTED) => &mut report.rejected,
            Ok(_) => &mut report.retrying,
            Err(error) => {
                tracing::warn!(%error, invoice_id = %row.invoice_id, "an e-invoice's outcome could not be written; it is asked again later");
                let invoice_id = row.invoice_id.clone();
                if let Err(error) = submissions.settle(waiting(row, now_ms)).await {
                    tracing::warn!(%error, %invoice_id, "an e-invoice could not be made to wait");
                }
                &mut report.unwritten
            }
        };
        *count = count.saturating_add(1);
    }
    Ok(report)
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

/// One pass: feeds every active store, then submits what is due. A store that fails is logged, counted
/// and skipped.
///
/// # Errors
///
/// The fleet or the due invoices could not be read.
pub async fn pass<E, K, F>(
    events: &E,
    catalog: &K,
    submissions: &dyn SubmissionStore,
    corrector: &Corrector,
    provider: &F,
    now_ms: i64,
) -> Result<SubmitReport, FeedError>
where
    E: EventStore,
    K: StoreCatalog,
    F: Fiscalization,
{
    let stores = catalog.active_stores().await.map_err(text)?;
    let mut stores_failed = 0_u32;
    for (tenant, store) in stores {
        if let Err(error) = feed_store(events, submissions, corrector, tenant, store, now_ms).await
        {
            stores_failed = stores_failed.saturating_add(1);
            tracing::warn!(%error, store = %store, "the e-invoice feed could not read a store this pass");
        }
    }
    let report = submit_due(submissions, corrector.numbers.as_ref(), provider, now_ms).await?;
    Ok(SubmitReport {
        stores_failed,
        ..report
    })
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

/// Runs [`pass`] every [`INTERVAL`] until `shutdown`, recording each pass as the task's health.
pub async fn run<E, K, F, Th, C>(
    events: E,
    catalog: K,
    submissions: Arc<dyn SubmissionStore>,
    corrector: Corrector,
    provider: F,
    (task_health, clock): (Th, C),
    shutdown: impl Future<Output = ()>,
) where
    E: EventStore,
    K: StoreCatalog,
    F: Fiscalization,
    Th: TaskHealthStore,
    C: ClockSource,
{
    tokio::pin!(shutdown);
    loop {
        let now_ms = clock.now().as_milliseconds_since_epoch();
        let passed = pass(
            &events,
            &catalog,
            submissions.as_ref(),
            &corrector,
            &provider,
            now_ms,
        )
        .await;
        match &passed {
            Ok(report) if *report != SubmitReport::default() => {
                tracing::info!(?report, "e-invoice submission pass");
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the e-invoice submission pass failed"),
        }
        let detail = pass_detail(passed.as_ref().ok());
        if let Err(error) = task_health
            .record_tick(EINVOICE_SUBMITTER, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording the e-invoice submitter's task health failed");
        }
        tokio::select! {
            () = &mut shutdown => return,
            () = tokio::time::sleep(INTERVAL) => {}
        }
    }
}

/// The health a pass records: well only when it finished, read every store and wrote every outcome. What the
/// provider refused or did not answer is the invoices' trouble, not the task's, and has its own alert.
fn pass_detail(report: Option<&SubmitReport>) -> serde_json::Value {
    let ok = report.is_some_and(|report| report.unwritten == 0 && report.stores_failed == 0);
    let counts = report.map_or_else(
        || serde_json::json!({}),
        |report| {
            serde_json::json!({
                "submitted": report.submitted,
                "rejected": report.rejected,
                "retrying": report.retrying,
                "unwritten": report.unwritten,
                "stores_failed": report.stores_failed,
            })
        },
    );
    tick_detail(ok, INTERVAL.as_secs(), counts)
}

/// The kind token a stored row carries, for a correction.
#[must_use]
pub fn kind_token(kind: EInvoiceKind) -> &'static str {
    match kind {
        EInvoiceKind::Replacement => "REPLACEMENT",
        EInvoiceKind::Adjustment => "ADJUSTMENT",
        EInvoiceKind::Unspecified | EInvoiceKind::Original => "ORIGINAL",
    }
}

#[cfg(test)]
mod tests;
