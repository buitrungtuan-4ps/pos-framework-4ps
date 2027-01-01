// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The submitter, fed from the event log and kept in a table
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)).
//!
//! Each tick reads every active store's log after the cursor it keeps, and an archived store's until it is
//! read to its end, records each
//! `fiscal.invoice.issued` once as `PENDING`, corrects the invoice of each `billing.bill.voided` bill
//! that has one ([`super::corrections`], ADR-0245) and queues each correction request for HQ
//! ([`super::requests`], ADR-0250), then submits the due invoices ([`super::due`]) through
//! the provider with #1350's retry rule ([`super::submitter`]): a failure that may pass is retried
//! with a doubling wait, a refusal stops. Nothing personal is kept: the buyer is a subject id.

use core::future::Future;
use core::num::{NonZeroU32, NonZeroUsize};
use core::pin::Pin;
use core::time::Duration;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use pos_ports::event_store::{EventStore, LogPosition};
use pos_ports::fiscalization::Fiscalization;
use pos_proto::determinism::ClockSource;
use pos_proto::einvoice::EInvoiceKind;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    BillingBillVoided, EventType, FiscalCorrectionRequested, FiscalInvoiceIssued,
};
use pos_proto::ids::{EventId, StoreId, TenantId};
use pos_proto::time::{CalendarDate, Timestamp};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::{Open, WireEnum as _};
use store_postgres::{OverdueStore, RecordOutcome, SubmissionRow};

use super::corrections::{
    Corrector, VoidOutcome, apply_held_void, apply_numbered_voids, correct_voided_bill,
};
use super::due::{SubmitReport, submit_due};
use crate::dashboard::projector::StoreCatalog;
use crate::health::{EINVOICE_SUBMITTER, TaskHealthStore, tick_detail};

/// Events one page reads from a store's log.
pub const PAGE: u32 = 500;
/// Pages one tick reads from one store, so a store far behind cannot starve the rest.
pub const PAGES_PER_TICK: u32 = 20;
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
    /// The tenant's stores with an unsubmitted invoice dated `near` or before, by store, counting those
    /// dated `past` or before apart. Dates are `YYYY-MM-DD`.
    fn overdue(
        &self,
        tenant: TenantId,
        near: String,
        past: String,
    ) -> FeedFuture<'_, Vec<OverdueStore>>;
}

pub(super) fn text<E: core::fmt::Display>(error: E) -> FeedError {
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

    fn overdue(
        &self,
        tenant: TenantId,
        near: String,
        past: String,
    ) -> FeedFuture<'_, Vec<OverdueStore>> {
        Box::pin(async move {
            Self::overdue(self, &tenant.to_string(), &near, &past)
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
                .filter(|row| {
                    !rows.values().any(|corrected| {
                        corrected.tenant_id == row.tenant_id
                            && Some(&corrected.invoice_number)
                                == row.corrects_invoice_number.as_ref()
                            && is_open(&corrected.state)
                    })
                })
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

    fn overdue(
        &self,
        tenant: TenantId,
        near: String,
        past: String,
    ) -> FeedFuture<'_, Vec<OverdueStore>> {
        let tenant = tenant.to_string();
        let found = self.rows().map(|rows| {
            let mut stores: BTreeMap<String, OverdueStore> = BTreeMap::new();
            for row in rows.values().filter(|row| {
                row.tenant_id == tenant && row.state != STATE_SUBMITTED && row.issued_on <= near
            }) {
                let store = stores
                    .entry(row.store_id.clone())
                    .or_insert_with(|| OverdueStore {
                        store_id: row.store_id.clone(),
                        near: 0,
                        past: 0,
                        earliest_issued_on: row.issued_on.clone(),
                    });
                store.near += 1;
                store.past += i64::from(row.issued_on <= past);
                if row.issued_on < store.earliest_issued_on {
                    store.earliest_issued_on.clone_from(&row.issued_on);
                }
            }
            stores.into_values().collect()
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

/// The number the store issued, whether or not another invoice holds it.
#[must_use]
pub fn issued_number(number: &str) -> &str {
    number
        .strip_prefix(TAKEN_PREFIX)
        .and_then(|taken| taken.rsplit_once('/'))
        .map_or(number, |(issued, _id)| issued)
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
/// and the correction of each voided bill's invoice, and moves the cursor. First it corrects the invoices
/// whose void waited for a number the vendor has since given. Returns how many invoices were new.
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
    let mut recorded =
        apply_numbered_voids(corrector, submissions, tenant, store, feed.now).await?;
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
        .map(|outcome| u32::from(outcome == VoidOutcome::Corrected))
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

/// One pass: feeds every active store, and every other with something to read, then submits what is due. A store that fails is logged, counted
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
    (provider, at_once): (&F, NonZeroUsize),
    now_ms: i64,
) -> Result<SubmitReport, FeedError>
where
    E: EventStore,
    K: StoreCatalog,
    F: Fiscalization,
{
    let mut stores = catalog.active_stores().await.map_err(text)?;
    let active: HashSet<_> = stores.iter().copied().collect();
    let others = catalog.stores_to_invoice().await.map_err(text)?;
    stores.extend(others.into_iter().filter(|store| !active.contains(store)));
    let mut stores_failed = 0_u32;
    for (tenant, store) in stores {
        if let Err(error) = feed_store(events, submissions, corrector, tenant, store, now_ms).await
        {
            stores_failed = stores_failed.saturating_add(1);
            tracing::warn!(%error, store = %store, "the e-invoice feed could not read a store this pass");
        }
    }
    let numbers = corrector.numbers.as_ref();
    let report = submit_due(submissions, numbers, provider, now_ms, at_once).await?;
    Ok(SubmitReport {
        stores_failed,
        ..report
    })
}

/// Runs [`pass`] every [`INTERVAL`] until `shutdown`, `at_once` invoices of a connection at a time, recording each pass as the task's health.
pub async fn run<E, K, F, Th, C>(
    events: E,
    catalog: K,
    submissions: Arc<dyn SubmissionStore>,
    corrector: Corrector,
    (provider, at_once): (F, NonZeroUsize),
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
            (&provider, at_once),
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
