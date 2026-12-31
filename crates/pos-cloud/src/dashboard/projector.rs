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
use core::time::Duration;
use std::collections::HashSet;

use pos_ports::PortError;
use pos_ports::event_store::EventStore;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};

use pos_cloud_reports::custom_data::{CustomValueStore, project_custom_values};

use pos_cloud_reports::dashboard::rows::pass::{PassSettings, project_rows};

use super::projection::RollupStore;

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
    let mut fleet = catalog.active_stores().await?;
    let active: HashSet<_> = fleet.iter().copied().collect();
    let others = catalog.stores_to_count().await?.into_iter();
    fleet.extend(others.filter(|store| !active.contains(store)));
    Ok(project_stores(events, rollups, fleet, settings).await.0)
}

/// Projects every store with events to count that is not in `waiting`, and adds to it those whose pass
/// failed: asked four times a second, a store that keeps failing would fill the log and the database.
///
/// # Errors
///
/// [`PortError`] only if the stores cannot be listed.
pub async fn project_ahead<E, R, Cat>(
    events: &E,
    rollups: &R,
    catalog: &Cat,
    settings: &FleetSettings,
    waiting: &mut HashSet<(TenantId, StoreId)>,
) -> Result<FleetReport, PortError>
where
    E: EventStore,
    R: RollupStore,
    Cat: StoreCatalog,
{
    let mut ahead = catalog.stores_to_count().await?;
    ahead.retain(|store| !waiting.contains(store));
    let (report, failed) = project_stores(events, rollups, ahead, settings).await;
    waiting.extend(failed);
    Ok(report)
}

/// Projects `fleet`, at most `settings.concurrency` at a time, and names the stores whose pass failed.
async fn project_stores<E, R>(
    events: &E,
    rollups: &R,
    fleet: Vec<(TenantId, StoreId)>,
    settings: &FleetSettings,
) -> (FleetReport, Vec<(TenantId, StoreId)>)
where
    E: EventStore,
    R: RollupStore,
{
    let mut failed = Vec::new();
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
                failed.push((tenant, store_id));
                tracing::error!(
                    %tenant, %store_id, %error,
                    "projecting a store's rollup failed; skipping it this pass"
                );
            }
        },
    )
    .await;
    (report, failed)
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

/// Runs the projector on `interval` until `shutdown` resolves: each tick folds the fleet's rollups,
/// then its custom values, and until the next one the stores that have events to count.
///
/// A listing failure is logged and retried on the next tick rather than crashing the cloud — a
/// dashboard one interval stale is a far smaller problem than a cloud that will not stay up.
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
    loop {
        let pass = project_fleet(&events, &rollups, &catalog, &settings).await;
        match project_custom_fleet(&events, &values, &catalog).await {
            Ok(custom) if custom.failed > 0 => tracing::warn!(
                failed = custom.failed,
                "custom-value projection failed for some stores; retrying next pass"
            ),
            Ok(_) => {}
            Err(error) => {
                tracing::error!(%error, "listing the fleet for custom values failed; will retry");
            }
        }
        let detail = match &pass {
            Ok(report) if report.folded > 0 || report.failed > 0 => {
                tracing::info!(
                    stores = report.stores,
                    folded = report.folded,
                    voids_dropped = report.voids_dropped,
                    failed = report.failed,
                    "rollup projector pass"
                );
                crate::health::tick_detail(
                    report.failed == 0,
                    interval.as_secs(),
                    serde_json::json!({
                        "stores": report.stores,
                        "folded": report.folded,
                        "failed": report.failed,
                    }),
                )
            }
            Ok(report) => {
                tracing::debug!("rollup projector found no new events");
                crate::health::tick_detail(
                    true,
                    interval.as_secs(),
                    serde_json::json!({ "stores": report.stores, "folded": 0, "failed": 0 }),
                )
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
        let mut waiting = HashSet::new();
        let next_sweep = tokio::time::Instant::now() + interval;
        while tokio::time::Instant::now() < next_sweep {
            tokio::select! {
                biased;
                () = &mut shutdown => {
                    tracing::info!("rollup projector shutting down");
                    return;
                }
                () = tokio::time::sleep(LIVE_INTERVAL.min(interval)) => {}
            }
            if let Err(error) =
                project_ahead(&events, &rollups, &catalog, &settings, &mut waiting).await
            {
                tracing::warn!(%error, "listing the stores with events to count failed; the next sweep tries again");
                tokio::select! {
                    biased;
                    () = &mut shutdown => return,
                    () = tokio::time::sleep_until(next_sweep) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use core::cell::Cell;
    use core::num::NonZeroUsize;

    use super::{FleetReport, FleetSettings, StoreCatalog, project_ahead, project_fleet};
    use crate::bounded::bounded;

    use pos_contract_tests::fixtures;
    use pos_fakes::FakeStore;
    use pos_ports::event_store::EventStore;
    use pos_ports::{PortError, Transactional as _, TxContext as _};
    use pos_proto::BusinessDate;
    use pos_proto::envelope::{EventEnvelope, RawPayload};
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::ulid::Ulid;

    use crate::dashboard::projection::{RollupError, StoredRollups, WholeRollup};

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

    /// A store whose pass fails is tried by the next sweep and not four times a second until then.
    #[tokio::test]
    async fn a_store_that_failed_waits_for_the_next_sweep() {
        struct Ahead;
        impl StoreCatalog for Ahead {
            async fn active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
                Ok(Vec::new())
            }
            async fn stores_to_count(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
                Ok(vec![(tenant(), store_id())])
            }
        }
        #[derive(Default)]
        struct Full(Mutex<u32>);
        impl WholeRollup for Full {
            async fn load(&self, _: TenantId, _: StoreId) -> Result<StoredRollups, RollupError> {
                *self.0.lock().expect("lock") += 1;
                Err(RollupError::store("full"))
            }
            async fn save(
                &self,
                _: TenantId,
                _: StoreId,
                _: &StoredRollups,
            ) -> Result<(), RollupError> {
                Ok(())
            }
        }
        let (events, rollups) = (FakeStore::new(), Full::default());
        let settings = FleetSettings::default();
        let mut waiting = std::collections::HashSet::new();
        for failed in [1, 0] {
            let pass = project_ahead(&events, &rollups, &Ahead, &settings, &mut waiting).await;
            assert_eq!(pass.expect("a pass").failed, failed);
        }
        assert_eq!(*rollups.0.lock().expect("lock"), 1);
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
