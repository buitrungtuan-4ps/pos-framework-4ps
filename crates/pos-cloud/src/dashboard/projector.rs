// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The background projector: keeps every store's materialised rollup current
//! ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)).
//!
//! [`project`] brings one store's rollup up to date; this is the loop
//! around it. On each tick it asks a [`StoreCatalog`] for the whole fleet's `(tenant, store)` pairs
//! and projects each, so the materialised rollup the `/v1` dashboard reads is never more than one
//! interval stale, whatever else fails. Ingest — the NATS cursor or the reconciliation re-push — only writes the event
//! log; this is the single writer of the rollup table, which is what keeps the fold in one place.
//!
//! Between two sweeps it asks every [`LIVE_INTERVAL`] which stores' logs are past their cursors, one small
//! query for the whole cell, and projects those, so an event is counted a fraction of a second after it
//! arrived ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 1). A store whose pass failed waits for the next sweep.
//!
//! Several stores at a time, at most [`FleetSettings::concurrency`]
//! ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)
//! decision 4): a pass is mostly waiting on the database, so overlapping stores' round trips is what
//! keeps a fleet's pass inside its interval. They run on the loop's own task; nothing is spawned.
//!
//! Robust by construction: one store's projection failing is logged and counted, not propagated, so
//! a single bad store never stalls the fleet; only a failure to *list* the fleet ends a tick, and
//! the next tick retries. Idempotent, because [`project`] advances a
//! per-store cursor and folds each event exactly once.

use core::future::Future;
use core::num::NonZeroUsize;
use core::pin::Pin;
use core::task::Poll;
use core::time::Duration;
use std::collections::{HashSet, VecDeque};

use pos_ports::PortError;
use pos_ports::event_store::EventStore;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};

use pos_cloud_reports::custom_data::{CustomValueStore, project_custom_values};

use pos_cloud_reports::dashboard::rows::pass::{PassSettings, project_rows};

use super::projection::{ProjectReport, RollupError, RollupStore};

use crate::bounded::bounded;

/// How often the projector sweeps the fleet, by default. Frequent enough that a dashboard is never
/// meaningfully stale, cheap because a store with no new events folds nothing.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(30);

/// How often the projector asks which stores have events to count, between two sweeps.
pub const LIVE_INTERVAL: Duration = Duration::from_millis(250);

/// How the projector runs, from `cloud.toml` (`projector_interval_secs` and `[projector]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FleetSettings {
    /// How often a pass starts.
    pub interval: Duration,
    /// How many stores a pass projects at a time.
    pub concurrency: NonZeroUsize,
    /// How each store's pass runs, its kept days among them.
    pub pass: PassSettings,
}

impl Default for FleetSettings {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            concurrency: NonZeroUsize::MIN,
            pass: PassSettings::default(),
        }
    }
}

/// Enumerates the `(tenant, store)` pairs whose rollups the projector maintains — the fleet.
///
/// The seam between the projector and the database, so the loop is tested without one.
/// `store-postgres` answers it from the registry's Active stores (ADR-0065) — a metadata read, not a
/// `SELECT DISTINCT` scan of the event log (the O4 perf-wave-2 change, ADR-0081).
pub trait StoreCatalog {
    /// Every Active `(tenant, store)` in the registry, across all tenants. A store with no events yet
    /// folds nothing; an archived store drops out (its stored rollup stays intact and readable).
    fn active_stores(
        &self,
    ) -> impl Future<Output = Result<Vec<(TenantId, StoreId)>, PortError>> + Send;

    /// Every store with events its rollup has not counted, whatever its state in the registry: what an
    /// archived store sends last is counted too (ADR-0384 decision 6).
    fn stores_to_count(
        &self,
    ) -> impl Future<Output = Result<Vec<(TenantId, StoreId)>, PortError>> + Send {
        async { Ok(Vec::new()) }
    }

    /// Every store the e-invoice feed has something to read or correct for, whatever its state in the
    /// registry: the last invoices of an archived store are owed to the tax authority like any other.
    fn stores_to_invoice(
        &self,
    ) -> impl Future<Output = Result<Vec<(TenantId, StoreId)>, PortError>> + Send {
        async { Ok(Vec::new()) }
    }
}

/// Takes the subjects a store has confirmed masking off its `erasures` node
/// ([ADR-0206](../../../../docs/adr/0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md)
/// decision 4), after a pass folded a `data.subject.masked` from it. Logs rather than fails: an id
/// left on the node is one the store skips, having confirmed it already.
pub trait ConfirmedErasures {
    /// Prunes one store's node.
    fn prune(&self, tenant: TenantId, store_id: StoreId) -> impl Future<Output = ()> + Send;
}

/// What one fleet-wide projection pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FleetReport {
    /// How many stores were projected successfully.
    pub stores: u64,
    /// How many events were folded across the whole fleet this pass.
    pub folded: u64,
    /// How many voids kept for a settle that never came were let go of (ADR-0358 decision 3).
    pub voids_dropped: u64,
    /// How many stores' projections failed (logged and skipped, not fatal).
    pub failed: u64,
}

/// Projects every active store once, and every other that has events to count, at most `settings.concurrency` at a time.
///
/// A per-store failure is logged and counted in [`FleetReport::failed`], never propagated — one
/// store's unreachable rollup row must not stop the rest of the fleet being kept current.
///
/// # Errors
///
/// [`PortError`] only if the fleet itself cannot be listed; per-store failures are absorbed.
pub async fn project_fleet<E, R, Cat>(
    events: &E,
    rollups: &R,
    catalog: &Cat,
    settings: &FleetSettings,
) -> Result<FleetReport, PortError>
where
    E: EventStore,
    R: RollupStore,
    Cat: StoreCatalog,
{
    let fleet = every_store(catalog).await?;
    Ok(project_stores(events, rollups, fleet, settings).await)
}

/// Projects `fleet`, at most `settings.concurrency` at a time.
async fn project_stores<E, R>(
    events: &E,
    rollups: &R,
    fleet: Vec<(TenantId, StoreId)>,
    settings: &FleetSettings,
) -> FleetReport
where
    E: EventStore,
    R: RollupStore,
{
    let mut report = FleetReport::default();
    let passes = fleet.into_iter().map(|(tenant, store_id)| async move {
        let pass = project_rows(events, rollups, (tenant, store_id), &settings.pass).await;
        (tenant, store_id, pass)
    });
    bounded(
        passes,
        settings.concurrency,
        |(tenant, store_id, pass)| match pass {
            Ok(pass) => {
                report.stores = report.stores.saturating_add(1);
                report.folded = report.folded.saturating_add(pass.folded);
                report.voids_dropped = report.voids_dropped.saturating_add(pass.voids_dropped);
            }
            Err(error) => {
                report.failed = report.failed.saturating_add(1);
                tracing::error!(
                    %tenant, %store_id, %error,
                    "projecting a store's rollup failed; skipping it this pass"
                );
            }
        },
    )
    .await;
    report
}

/// Projects every store's custom values once ([ADR-0194](../../../../docs/adr/0194-custom-data-is-declared-and-personal-fields-are-kept-apart.md)
/// decision 3), as [`project_fleet`] projects its rollups: a store that fails is logged by its ids
/// and counted, never propagated. A store whose pass folded a confirmed erasure has its `erasures`
/// node pruned ([`ConfirmedErasures`]).
///
/// # Errors
///
/// [`PortError`] only if the fleet itself cannot be listed.
pub async fn project_custom_fleet<E, V, Cat>(
    events: &E,
    values: &V,
    catalog: &Cat,
) -> Result<FleetReport, PortError>
where
    E: EventStore,
    V: CustomValueStore + ConfirmedErasures,
    Cat: StoreCatalog,
{
    let mut report = FleetReport::default();
    for (tenant, store_id) in catalog.active_stores().await? {
        match project_custom_values(events, values, tenant, store_id).await {
            Ok(pass) => {
                report.stores = report.stores.saturating_add(1);
                report.folded = report.folded.saturating_add(pass.read);
                if pass.answered {
                    values.prune(tenant, store_id).await;
                }
            }
            Err(error) => {
                report.failed = report.failed.saturating_add(1);
                tracing::error!(
                    %tenant, %store_id, %error,
                    "projecting a store's custom values failed; skipping it this pass"
                );
            }
        }
    }
    Ok(report)
}

/// Runs the projector until `shutdown` resolves.
///
/// Every [`LIVE_INTERVAL`] it asks which stores have events to count, and every `settings.interval` it
/// sweeps every store and the custom values. All of it goes through one [`Counting`], so that a store with a
/// long log to catch up on, or a sweep of a thousand, holds back nobody else's sale.
///
/// A listing failure is logged and retried rather than crashing the cloud: a dashboard one interval stale is
/// a far smaller problem than a cloud that will not stay up. A sweep that does not end records no tick, which
/// is what the health page and its alert go by.
pub async fn run<E, R, V, Cat, C, H>(
    events: E,
    rollups: R,
    values: V,
    catalog: Cat,
    clock: C,
    health: H,
    settings: FleetSettings,
    shutdown: impl Future<Output = ()>,
) where
    E: EventStore,
    R: RollupStore,
    V: CustomValueStore + ConfirmedErasures,
    Cat: StoreCatalog,
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    let interval = settings.interval;
    let pass =
        |(tenant, store_id)| project_rows(&events, &rollups, (tenant, store_id), &settings.pass);
    let mut counting = Counting::new(settings.concurrency);
    let mut next_ask = tokio::time::Instant::now();
    loop {
        let listed = every_store(&catalog).await;
        if let Ok(stores) = &listed {
            counting.sweep(stores);
        }
        let next_sweep = tokio::time::Instant::now() + interval;
        let custom = sweep_custom_values(&events, &values, &catalog);
        tokio::pin!(custom);
        let (mut custom_done, mut ticked) = (false, false);
        while !ticked || !custom_done || tokio::time::Instant::now() < next_sweep {
            counting.start(&pass);
            if !ticked && counting.swept() {
                record_sweep(&health, &clock, interval, &listed, counting.take_report()).await;
                ticked = true;
            }
            tokio::select! {
                biased;
                () = &mut shutdown => {
                    tracing::info!("rollup projector shutting down");
                    return;
                }
                () = counting.one_done() => {}
                () = &mut custom, if !custom_done => custom_done = true,
                () = tokio::time::sleep_until(next_ask) => {
                    next_ask = tokio::time::Instant::now() + LIVE_INTERVAL.min(interval);
                    match catalog.stores_to_count().await {
                        Ok(ahead) => counting.ahead(&ahead),
                        Err(error) => {
                            tracing::warn!(%error, "listing the stores with events to count failed; asked again soon");
                        }
                    }
                }
            }
        }
    }
}

/// Every active store, and every other with events to count.
async fn every_store<Cat: StoreCatalog>(
    catalog: &Cat,
) -> Result<Vec<(TenantId, StoreId)>, PortError> {
    let mut fleet = catalog.active_stores().await?;
    let active: HashSet<_> = fleet.iter().copied().collect();
    let others = catalog.stores_to_count().await?.into_iter();
    fleet.extend(others.filter(|store| !active.contains(store)));
    Ok(fleet)
}

/// Projects every store's custom values once, and logs what failed.
async fn sweep_custom_values<E, V, Cat>(events: &E, values: &V, catalog: &Cat)
where
    E: EventStore,
    V: CustomValueStore + ConfirmedErasures,
    Cat: StoreCatalog,
{
    match project_custom_fleet(events, values, catalog).await {
        Ok(custom) if custom.failed > 0 => tracing::warn!(
            failed = custom.failed,
            "custom-value projection failed for some stores; retrying next pass"
        ),
        Ok(_) => {}
        Err(error) => {
            tracing::error!(%error, "listing the fleet for custom values failed; will retry");
        }
    }
}

/// Logs a sweep and records its tick, with what was counted since the one before.
async fn record_sweep<C, H>(
    health: &H,
    clock: &C,
    interval: Duration,
    listed: &Result<Vec<(TenantId, StoreId)>, PortError>,
    report: FleetReport,
) where
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    let counts = serde_json::json!({
        "stores": report.stores, "folded": report.folded, "failed": report.failed,
    });
    let detail = match listed {
        Ok(_) => {
            if report.folded > 0 || report.failed > 0 {
                tracing::info!(
                    stores = report.stores,
                    folded = report.folded,
                    voids_dropped = report.voids_dropped,
                    failed = report.failed,
                    "rollup projector pass"
                );
            } else {
                tracing::debug!("rollup projector found no new events");
            }
            crate::health::tick_detail(report.failed == 0, interval.as_secs(), counts)
        }
        Err(error) => {
            tracing::error!(%error, "listing the fleet for projection failed; will retry");
            crate::health::tick_detail(false, interval.as_secs(), serde_json::json!({}))
        }
    };
    // Best-effort health telemetry: a failure to record must never crash the projector loop.
    if let Err(error) = health
        .record_tick(crate::health::ROLLUP_PROJECTOR, clock.now(), &detail)
        .await
    {
        tracing::warn!(%error, "recording projector task health failed");
    }
}

/// A store and its pass at work.
type Running<F> = ((TenantId, StoreId), Pin<Box<F>>);

/// The passes at work and the stores that wait for one, each store in one place at a time: two passes of one
/// store would only conflict. Stores with events to count go before those a sweep merely visits.
struct Counting<F> {
    limit: NonZeroUsize,
    running: Vec<Running<F>>,
    queue: VecDeque<(TenantId, StoreId)>,
    /// The stores a sweep named and that have not been visited since.
    to_visit: HashSet<(TenantId, StoreId)>,
    /// The stores whose pass failed: asked four times a second, one that keeps failing would fill the log, so
    /// it waits for the next sweep.
    failed: HashSet<(TenantId, StoreId)>,
    report: FleetReport,
}

impl<F: Future<Output = Result<ProjectReport, RollupError>>> Counting<F> {
    fn new(limit: NonZeroUsize) -> Self {
        Self {
            limit,
            running: Vec::with_capacity(limit.get()),
            queue: VecDeque::new(),
            to_visit: HashSet::new(),
            failed: HashSet::new(),
            report: FleetReport::default(),
        }
    }

    /// Visits every store of `stores`, those whose pass failed among them.
    fn sweep(&mut self, stores: &[(TenantId, StoreId)]) {
        self.failed.clear();
        self.to_visit = stores.iter().copied().collect();
        let held: HashSet<_> = self.queue.iter().copied().collect();
        self.queue
            .extend(stores.iter().filter(|store| !held.contains(*store)));
    }

    /// Puts the stores with events to count before the others.
    fn ahead(&mut self, stores: &[(TenantId, StoreId)]) {
        let stores: HashSet<_> = stores
            .iter()
            .filter(|store| !self.failed.contains(*store))
            .filter(|store| !self.at_work(**store))
            .copied()
            .collect();
        self.queue.retain(|store| !stores.contains(store));
        for store in stores {
            self.queue.push_front(store);
        }
    }

    /// Starts as many passes as there is room for.
    fn start(&mut self, pass: impl Fn((TenantId, StoreId)) -> F) {
        while self.running.len() < self.limit.get() {
            // One at work is visited already, and a sweep's own entry for it stays until it is done.
            let Some(at) = (0..self.queue.len())
                .find(|at| self.queue.get(*at).is_some_and(|next| !self.at_work(*next)))
            else {
                return;
            };
            if let Some(store) = self.queue.remove(at) {
                self.running.push((store, Box::pin(pass(store))));
            }
        }
    }

    fn at_work(&self, store: (TenantId, StoreId)) -> bool {
        self.running.iter().any(|(key, _)| *key == store)
    }

    /// Ends when a pass does, and counts it. Never, while none runs.
    async fn one_done(&mut self) {
        let (at, outcome) = core::future::poll_fn(|context| {
            for (at, (_, pass)) in self.running.iter_mut().enumerate() {
                if let Poll::Ready(outcome) = pass.as_mut().poll(context) {
                    return Poll::Ready((at, outcome));
                }
            }
            Poll::Pending
        })
        .await;
        let ((tenant, store_id), _) = self.running.swap_remove(at);
        self.to_visit.remove(&(tenant, store_id));
        match outcome {
            Ok(pass) => {
                self.report.stores = self.report.stores.saturating_add(1);
                self.report.folded = self.report.folded.saturating_add(pass.folded);
                self.report.voids_dropped =
                    self.report.voids_dropped.saturating_add(pass.voids_dropped);
            }
            Err(error) => {
                self.report.failed = self.report.failed.saturating_add(1);
                self.failed.insert((tenant, store_id));
                tracing::error!(
                    %tenant, %store_id, %error,
                    "projecting a store's rollup failed; the next sweep tries it again"
                );
            }
        }
    }

    /// Whether the last sweep has visited every store it named.
    fn swept(&self) -> bool {
        self.to_visit.is_empty()
    }

    fn take_report(&mut self) -> FleetReport {
        core::mem::take(&mut self.report)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use core::cell::Cell;
    use core::num::NonZeroUsize;

    use super::{Counting, FleetReport, FleetSettings, StoreCatalog, project_fleet};
    use crate::bounded::bounded;

    use pos_contract_tests::fixtures;
    use pos_fakes::FakeStore;
    use pos_ports::event_store::EventStore;
    use pos_ports::{PortError, Transactional as _, TxContext as _};
    use pos_proto::BusinessDate;
    use pos_proto::envelope::{EventEnvelope, RawPayload};
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::ulid::Ulid;

    use crate::dashboard::projection::{ProjectReport, RollupError, StoredRollups, WholeRollup};

    fn store_id() -> StoreId {
        StoreId::new(Ulid::from_u128(0x0ADA))
    }

    fn tenant() -> TenantId {
        TenantId::new(Ulid::from_u128(0x7E11A))
    }

    fn dated(count: u32, year: i16, month: u8, day: u8) -> Vec<EventEnvelope<RawPayload>> {
        let date = BusinessDate::from_ymd(year, month, day).expect("a valid date");
        let mut events = fixtures::activations(store_id(), 1, count);
        for event in &mut events {
            event.business_date = date;
        }
        events
    }

    async fn append(store: &FakeStore, events: &[EventEnvelope<RawPayload>]) {
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, events).await.expect("append");
        tx.commit().await.expect("commit");
    }

    #[derive(Default)]
    struct FakeRollups {
        rows: Mutex<HashMap<(TenantId, StoreId), StoredRollups>>,
    }

    impl WholeRollup for FakeRollups {
        async fn load(
            &self,
            tenant: TenantId,
            store: StoreId,
        ) -> Result<StoredRollups, RollupError> {
            Ok(self
                .rows
                .lock()
                .expect("lock")
                .get(&(tenant, store))
                .cloned()
                .unwrap_or_default())
        }

        async fn save(
            &self,
            tenant: TenantId,
            store: StoreId,
            rollups: &StoredRollups,
        ) -> Result<(), RollupError> {
            self.rows
                .lock()
                .expect("lock")
                .insert((tenant, store), rollups.clone());
            Ok(())
        }
    }

    /// A fixed fleet listing.
    struct Catalog(Vec<(TenantId, StoreId)>);

    impl StoreCatalog for Catalog {
        async fn active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    async fn a_pass_folds_every_store_in_the_fleet_then_is_idempotent() {
        let events = FakeStore::new();
        append(&events, &dated(3, 2026, 3, 15)).await;
        let rollups = FakeRollups::default();
        let catalog = Catalog(vec![(tenant(), store_id())]);

        let first = project_fleet(&events, &rollups, &catalog, &FleetSettings::default())
            .await
            .expect("first pass");
        assert_eq!(
            first,
            FleetReport {
                stores: 1,
                folded: 3,
                voids_dropped: 0,
                failed: 0
            }
        );

        // The rollup is now populated for (tenant, store).
        let state = rollups.load(tenant(), store_id()).await.expect("load");
        let total: u64 = state.days.values().map(|day| day.total_events).sum();
        assert_eq!(total, 3);

        // A second pass with no new events folds nothing — the per-store cursor did not move.
        let second = project_fleet(&events, &rollups, &catalog, &FleetSettings::default())
            .await
            .expect("second pass");
        assert_eq!(second.folded, 0, "an idempotent pass folds nothing");
        assert_eq!(second.stores, 1);
    }

    /// A store archived in the registry is no longer in the fleet, and what it sent last is still counted.
    #[tokio::test]
    async fn an_archived_store_is_counted_while_it_has_events() {
        struct Archived;
        impl StoreCatalog for Archived {
            async fn active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
                Ok(Vec::new())
            }
            async fn stores_to_count(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
                Ok(vec![(tenant(), store_id())])
            }
        }
        let events = FakeStore::new();
        append(&events, &dated(3, 2026, 3, 15)).await;
        let rollups = FakeRollups::default();
        let pass = project_fleet(&events, &rollups, &Archived, &FleetSettings::default()).await;
        assert_eq!(pass.expect("a pass").folded, 3);
    }

    fn store(n: u128) -> (TenantId, StoreId) {
        (tenant(), StoreId::new(Ulid::from_u128(n)))
    }

    fn two() -> NonZeroUsize {
        NonZeroUsize::new(2).expect("positive")
    }

    /// A store whose pass fails is tried by the next sweep and not four times a second until then.
    #[tokio::test]
    async fn a_store_that_failed_waits_for_the_next_sweep() {
        let tried = Cell::new(0);
        let pass = |_| {
            tried.set(tried.get() + 1);
            async { Err(RollupError::store("full")) }
        };
        let mut counting = Counting::new(two());
        for expected in [1, 1, 2] {
            if expected == 2 {
                counting.sweep(&[store(1)]);
            }
            counting.ahead(&[store(1)]);
            counting.start(pass);
            if !counting.running.is_empty() {
                counting.one_done().await;
            }
            assert_eq!(tried.get(), expected);
        }
        assert_eq!(counting.take_report().failed, 2);
    }

    /// One store with a long log and a sweep of many hold back nobody else's sale: a store with events to
    /// count is next, and never at work twice.
    #[tokio::test(start_paused = true)]
    async fn a_sale_is_counted_beside_a_long_pass_and_before_a_sweep() {
        let started = Mutex::new(Vec::new());
        let pass = |(_, of): (TenantId, StoreId)| {
            started.lock().expect("lock").push(of);
            let long = if of == store(1).1 { 60_000 } else { 10 };
            async move {
                tokio::time::sleep(core::time::Duration::from_millis(long)).await;
                Ok(ProjectReport::default())
            }
        };
        let all: Vec<_> = (1..=100).map(store).collect();
        let mut counting = Counting::new(two());
        counting.sweep(&all);
        counting.start(pass);
        counting.ahead(&[store(1), store(90)]);
        counting.one_done().await;
        counting.start(pass);
        let started_first = started.lock().expect("lock").clone();
        assert_eq!(started_first, [store(1).1, store(2).1, store(90).1]);
        assert!(!counting.swept());
        while !counting.running.is_empty() {
            counting.one_done().await;
            counting.start(pass);
        }
        assert!(counting.swept());
        assert_eq!(counting.take_report().stores, 100, "each store once");
    }

    #[tokio::test]
    async fn an_empty_fleet_projects_nothing() {
        let events = FakeStore::new();
        let rollups = FakeRollups::default();
        let catalog = Catalog(Vec::new());

        let report = project_fleet(&events, &rollups, &catalog, &FleetSettings::default())
            .await
            .expect("pass");
        assert_eq!(report, FleetReport::default(), "nothing to do");
    }

    /// ADR-0305 decision 4: no more than the limit run at once, and every job finishes.
    #[tokio::test]
    async fn the_fleet_runs_at_most_its_concurrency_at_once() {
        let (running, most, finished) =
            (Cell::new(0_usize), Cell::new(0_usize), Cell::new(0_usize));
        let jobs = (0..20).map(|_| async {
            running.set(running.get() + 1);
            most.set(most.get().max(running.get()));
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
            running.set(running.get() - 1);
        });
        let limit = NonZeroUsize::new(4).expect("four");
        bounded(jobs, limit, |()| finished.set(finished.get() + 1)).await;
        assert_eq!((most.get(), finished.get()), (4, 20));

        // And the fleet: five stores, two at a time, each folded once.
        let events = FakeStore::new();
        let stores: Vec<_> = (1..=5_u128)
            .map(|n| (tenant(), StoreId::new(Ulid::from_u128(0x5000 + n))))
            .collect();
        for (_, store) in &stores {
            append(&events, &fixtures::activations(*store, 1, 2)).await;
        }
        let settings = FleetSettings {
            concurrency: NonZeroUsize::new(2).expect("two"),
            ..FleetSettings::default()
        };
        let report = project_fleet(
            &events,
            &FakeRollups::default(),
            &Catalog(stores),
            &settings,
        )
        .await
        .expect("a pass");
        assert_eq!(
            report,
            FleetReport {
                stores: 5,
                folded: 10,
                voids_dropped: 0,
                failed: 0
            }
        );
    }
}
