// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The reconciliation seam ([ADR-0040](../../../docs/adr/0040-reconciliation.md)).
//!
//! Reconciliation is a diff: an edge reports the event ids it holds for a store, and the cloud
//! answers with the subset its own event log lacks — the ids to re-push through `/internal/ingest`.
//! The cloud cannot compute this alone, because ULIDs are not a dense sequence and a gap is invisible
//! from the cloud's rows; only the edge knows the true set. This seam is the cloud's half — the
//! set-membership query — behind which `store-postgres` answers `event_id = ANY(candidates)` and a
//! fake answers from a set.

use core::future::Future;

use pos_proto::Timestamp;
use pos_proto::chain::ChainHash;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{EventId, StoreId, TenantId};
use pos_proto::time::BusinessDate;

mod days;

/// A failure of the reconciliation store itself — the database is unreachable.
#[derive(Debug, thiserror::Error)]
#[error("the reconciliation store failed: {0}")]
pub struct ReconcileError(String);

impl ReconcileError {
    /// A store failure carrying a human-readable reason (for the server's log).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Answers "which of these ids am I missing?" for one store.
pub trait ReconcileStore {
    /// Of the `candidates` an edge reports holding for `(tenant, store)`, returns exactly those the
    /// cloud's event log does **not** contain — the ids the edge should re-push. The order and
    /// duplicates of `candidates` need not be preserved; membership is what matters.
    ///
    /// # Errors
    ///
    /// [`ReconcileError`] if the store could not be read.
    fn absent_event_ids(
        &self,
        tenant: TenantId,
        store: StoreId,
        candidates: &[EventId],
    ) -> impl Future<Output = Result<Vec<EventId>, ReconcileError>> + Send;
}

/// What a store counted for one business day of its log
/// ([ADR-0381](../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreDay {
    /// The day.
    pub business_date: BusinessDate,
    /// How many events the store committed for it.
    pub events: u32,
    /// The last of them.
    pub last_event_id: EventId,
    /// That event's chain hash, as the store computed it.
    pub last_hash: ChainHash,
}

/// What the cloud holds of one business day of a store.
#[derive(Debug, Clone)]
pub struct HeldDay {
    /// The day.
    pub business_date: BusinessDate,
    /// How many events of it the cloud holds.
    pub events: u32,
    /// The store's last event of the day, where the cloud holds it.
    pub last_event: Option<EventEnvelope<RawPayload>>,
}

/// A business day the cloud's log is short of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayGap {
    /// The day.
    pub business_date: BusinessDate,
    /// How many events the store counted.
    pub store_events: u32,
    /// How many the cloud holds.
    pub cloud_events: u32,
}

/// What comparing a store's days with the cloud's found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DayComparison {
    /// The days whose events the store has to name one by one, newest first.
    pub differing: Vec<BusinessDate>,
    /// Those of them the cloud is short of, or holds another last event of. Not among them is a day the
    /// cloud only holds more of, which is what a replaced box leaves behind.
    pub gaps: Vec<DayGap>,
    /// The days compared that are no gap.
    pub whole: Vec<BusinessDate>,
}

/// Compares `store`'s days with those the cloud holds. A day not in `held` is not compared: its month is
/// archived. Pure.
#[must_use]
pub fn compare_days(store: &[StoreDay], held: &[HeldDay]) -> DayComparison {
    let mut found = DayComparison::default();
    for day in store {
        let Some(cloud) = held
            .iter()
            .find(|held| held.business_date == day.business_date)
        else {
            continue;
        };
        let same_end = cloud
            .last_event
            .as_ref()
            .is_some_and(|event| crate::chain_audit::is_hashed_as(event, &day.last_hash));
        if cloud.events < day.events || !same_end {
            found.gaps.push(DayGap {
                business_date: day.business_date,
                store_events: day.events,
                cloud_events: cloud.events,
            });
        } else {
            found.whole.push(day.business_date);
        }
        if cloud.events != day.events || !same_end {
            found.differing.push(day.business_date);
        }
    }
    found.differing.sort_unstable_by(|a, b| b.cmp(a));
    found
}

/// What the cloud holds of a store's days, and the days it is short of.
pub trait DayStore {
    /// What the cloud holds of each of `days`, without those in a month archived for the store.
    ///
    /// # Errors
    ///
    /// [`ReconcileError`] if the store could not be read.
    fn held_days(
        &self,
        tenant: TenantId,
        store: StoreId,
        days: &[StoreDay],
    ) -> impl Future<Output = Result<Vec<HeldDay>, ReconcileError>> + Send;

    /// Lets go of the store's kept gaps `found` says are whole, and of the others it does not name unless a
    /// person acknowledged them. With `keep`, keeps those it names.
    ///
    /// # Errors
    ///
    /// [`ReconcileError`] if the store could not be written.
    fn settle_gaps(
        &self,
        tenant: TenantId,
        store: StoreId,
        found: &DayComparison,
        keep: bool,
        now: Timestamp,
    ) -> impl Future<Output = Result<(), ReconcileError>> + Send;
}

/// One reconciliation run, for the console history read model
/// ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md)). Counts and a timestamp only — a run
/// is device/store telemetry, never event contents or a customer identifier.
#[derive(Debug, Clone)]
pub struct ReconcileRun {
    /// The run's ULID string (chronological when ordered).
    pub run_id: String,
    /// The store the diff was for.
    pub store: StoreId,
    /// How many ids the edge offered in its manifest (the window it reconciled).
    pub candidates_offered: u32,
    /// How many of them the cloud was missing — the ids it asked the edge to re-push.
    pub missing_found: u32,
    /// How many events the store said it had sent again, once a comparison of days ends (ADR-0381).
    pub events_resent: u32,
    /// When the diff ran, stamped from the server clock.
    pub ran_at: Timestamp,
}

/// Records and lists reconciliation runs — the history behind `POST /internal/reconcile` (which
/// records one run per diff) and `GET /admin/reconcile` (which lists them). Kept beside
/// [`ReconcileStore`] because the same store answers both.
pub trait ReconcileRunStore {
    /// Appends one run to `tenant`'s history. Best-effort at the call site: a failure to record must
    /// not fail the diff the edge is waiting on.
    ///
    /// # Errors
    ///
    /// [`ReconcileError`] if the store could not be written.
    fn record_run(
        &self,
        tenant: TenantId,
        run: &ReconcileRun,
    ) -> impl Future<Output = Result<(), ReconcileError>> + Send;

    /// Lists `tenant`'s most recent runs, newest first, capped at `limit`. An optional `store` narrows
    /// to one store; `None` reads across the tenant's stores.
    ///
    /// # Errors
    ///
    /// [`ReconcileError`] if the store could not be read.
    fn list_runs(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<ReconcileRun>, ReconcileError>> + Send;
}
