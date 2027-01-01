// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rows equal a fold of the whole log (ADR-0305 decision 2): [`assert_rows_agree`] projects a
//! log into a strict row store at several page sizes and holds every row, and every report read
//! from them, to what folding the whole log into one rollup gives. The folds' own tests call it on
//! their fixtures, so every fixture the folds are tested with is also an equivalence case.

use core::num::NonZeroU32;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use pos_fakes::FakeStore;
use pos_ports::event_store::{EventStore as _, LogPosition};
use pos_ports::{Transactional as _, TxContext as _};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{EventId, StoreId, TenantId};
use pos_proto::ulid::Ulid;

use super::counted::CountedIds;
use super::pass::{PassSettings, project_rows};
use super::store::{DayColumn, KeptRows, RollupStore, RowChanges, Select, WholeRollup};
use super::{DayRow, RollupHead, RollupRows};
use crate::dashboard::projection::{
    RollupError, StoredRollups, dashboard, fold_all, revenue, vendor_days, xz_report,
};
use crate::dashboard::rollup::{RollupWindow, render_revenue_window, render_window, window_slice};

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(0x7E))
}

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x5707))
}

/// A row store as strict as the tables: a created row that exists, or a stale cursor, conflicts.
#[derive(Debug, Default)]
pub(crate) struct RowFake(Mutex<RowState>);

#[derive(Debug, Default)]
pub(crate) struct RowState {
    pub(crate) cursor: Option<LogPosition>,
    pub(crate) rows: RollupRows,
    pub(crate) conflicts: u32,
    pub(crate) counted: CountedIds,
    /// How many days' ids were looked up.
    pub(crate) looked_up: usize,
    pub(crate) pruned: Vec<u32>,
    /// The next keyed day load returns nothing, as a day the batch failed to name would.
    pub(crate) miss_next_day_load: bool,
}

impl RowFake {
    pub(crate) fn with(&self, read: impl FnOnce(&mut RowState)) {
        read(&mut self.0.lock().expect("lock"));
    }

    fn state<T>(&self, read: impl FnOnce(&mut RowState) -> T) -> T {
        read(&mut self.0.lock().expect("lock"))
    }
}

fn pick<T: Clone>(rows: &BTreeMap<String, T>, select: Select<'_>) -> BTreeMap<String, T> {
    rows.iter()
        .filter(|(key, _)| match select {
            Select::Keys(keys) => keys.contains(*key),
            Select::All => true,
        })
        .map(|(key, row)| (key.clone(), row.clone()))
        .collect()
}

fn created_exists<T>(rows: &BTreeMap<String, T>, inserted: &BTreeMap<String, T>) -> bool {
    inserted.keys().any(|key| rows.contains_key(key))
}

impl RollupStore for RowFake {
    async fn head_cursor(
        &self,
        _: TenantId,
        _: StoreId,
    ) -> Result<Option<LogPosition>, RollupError> {
        Ok(self.state(|state| state.cursor))
    }

    async fn load_head(&self, _: TenantId, _: StoreId) -> Result<RollupHead, RollupError> {
        Ok(self.state(|state| state.rows.head.clone()))
    }

    async fn load_kept(
        &self,
        _: TenantId,
        _: StoreId,
        select: Select<'_>,
    ) -> Result<KeptRows, RollupError> {
        Ok(self.state(|state| {
            (
                pick(&state.rows.bills, select),
                pick(&state.rows.orders, select),
            )
        }))
    }

    async fn load_days(
        &self,
        _: TenantId,
        _: StoreId,
        select: Select<'_>,
    ) -> Result<BTreeMap<String, DayRow>, RollupError> {
        Ok(self.state(|state| {
            if matches!(select, Select::Keys(_)) && core::mem::take(&mut state.miss_next_day_load) {
                return BTreeMap::new();
            }
            pick(&state.rows.days, select)
        }))
    }

    async fn load_counted(
        &self,
        _: TenantId,
        _: StoreId,
        days: &BTreeSet<i32>,
    ) -> Result<CountedIds, RollupError> {
        Ok(self.state(|state| {
            state.looked_up += days.len();
            let mut counted = state.counted.clone();
            counted.retain(|day, _| days.contains(day));
            counted
        }))
    }

    async fn write_rows(
        &self,
        _: TenantId,
        _: StoreId,
        changes: &RowChanges,
    ) -> Result<(), RollupError> {
        self.state(|state| {
            let rows = &state.rows;
            let stale = changes.loaded_cursor != state.cursor;
            if stale
                || created_exists(&rows.days, &changes.days.inserted)
                || created_exists(&rows.bills, &changes.bills.inserted)
                || created_exists(&rows.orders, &changes.orders.inserted)
            {
                state.conflicts += 1;
                return Err(RollupError::Conflict("a created row exists".to_owned()));
            }
            changes.days.apply_to(&mut state.rows.days);
            changes.bills.apply_to(&mut state.rows.bills);
            changes.orders.apply_to(&mut state.rows.orders);
            state.rows.head = changes.head.clone();
            state.cursor = Some(changes.cursor);
            for (day, ids) in &changes.counted {
                state.counted.entry(*day).or_default().extend(ids);
            }
            Ok(())
        })
    }

    async fn reset(&self, _: TenantId, _: StoreId) -> Result<(), RollupError> {
        self.with(|state| *state = RowState::default());
        Ok(())
    }

    async fn read_days(
        &self,
        _: TenantId,
        _: StoreId,
        column: DayColumn,
        window: &RollupWindow,
    ) -> Result<Vec<(String, DayRow)>, RollupError> {
        let days: Vec<(String, DayRow)> = self.state(|state| {
            let days = state.rows.days.iter().filter(|(_, day)| column.has(day));
            days.map(|(date, day)| (date.clone(), day.clone()))
                .collect()
        });
        Ok(window_slice(days, |(date, _)| date.as_str(), window))
    }

    async fn newest_day(
        &self,
        _: TenantId,
        _: StoreId,
        column: DayColumn,
    ) -> Result<Option<String>, RollupError> {
        Ok(self.state(|state| {
            let mut days = state.rows.days.iter().rev();
            days.find(|(_, day)| column.has(day))
                .map(|(date, _)| date.clone())
        }))
    }

    async fn revenue_by_store(
        &self,
        _: TenantId,
        _: &RollupWindow,
        _: pos_cloud_api::paging::PageRequest,
    ) -> Result<pos_cloud_api::paging::Page<crate::types::StoreRevenue>, RollupError> {
        Ok(pos_cloud_api::paging::Page::new(Vec::new(), 0))
    }

    async fn reported(
        &self,
        _: TenantId,
        _: Option<StoreId>,
        _: &RollupWindow,
    ) -> Result<Vec<store_postgres::StoreReportedRow>, RollupError> {
        Ok(Vec::new())
    }

    async fn prune_kept(
        &self,
        _: TenantId,
        _: StoreId,
        keep_days: u32,
    ) -> Result<u64, RollupError> {
        self.with(|state| state.pruned.push(keep_days));
        Ok(0)
    }
}

/// `events` as one store's log, each with its own id in log order (the folds' fixtures often
/// share one).
fn as_log(events: &[EventEnvelope<RawPayload>]) -> Vec<EventEnvelope<RawPayload>> {
    let mut log = events.to_vec();
    for (at, event) in (0_u128..).zip(&mut log) {
        event.event_id = EventId::new(Ulid::from_u128(0x0100_0000 + at));
        event.store_id = store();
    }
    log
}

/// Drives `future` on a runtime of its own, on a thread of its own, so a caller inside a runtime
/// (an async test) can use it too.
fn run<T: Send>(future: impl Future<Output = T> + Send) -> T {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .build()
                    .expect("a runtime")
                    .block_on(future)
            })
            .join()
            .expect("the run did not panic")
    })
}

/// Projects `events` into a fresh [`RowFake`] a page of `page` events at a time.
pub(crate) async fn projected(events: &[EventEnvelope<RawPayload>], page: u32) -> RowFake {
    let log = FakeStore::new();
    let mut tx = log.begin().await.expect("begin");
    log.append(&mut tx, &as_log(events)).await.expect("append");
    tx.commit().await.expect("commit");
    let rows = RowFake::default();
    let settings = PassSettings {
        page: NonZeroU32::new(page).expect("a page"),
        kept_days: None,
    };
    project_rows(&log, &rows, (tenant(), store()), &settings)
        .await
        .expect("project");
    rows
}

/// The fold of the whole log into one rollup.
fn whole(events: &[EventEnvelope<RawPayload>]) -> StoredRollups {
    let mut state = StoredRollups::default();
    for event in events {
        fold_all(&mut state, event);
    }
    state
}

/// Holds the rows a projection writes, and every report read from them, to the whole-log fold of
/// the same `events`, at page sizes from one event to the default; and no page conflicts, so the
/// rows a page loads are every row it touches.
pub(crate) fn assert_rows_agree(events: &[EventEnvelope<RawPayload>]) {
    let expected = whole(&as_log(events));
    let window = RollupWindow::default();
    let expected_rows = RollupRows::from_stored(expected.clone());
    for page in [1, 2, 5, 512] {
        run(async {
            let rows = projected(events, page).await;
            rows.with(|state| {
                assert_eq!(
                    state.conflicts, 0,
                    "page {page}: a page touched a row it did not load"
                );
                assert_eq!(state.rows, expected_rows, "page {page}: the rows differ");
            });
            let (t, s) = (tenant(), store());
            let read = dashboard(&rows, t, s, &window).await.expect("dashboard");
            assert_eq!(
                read,
                render_window(expected.days.clone(), &window),
                "page {page}"
            );
            let read = revenue(&rows, t, s, &window).await.expect("revenue");
            assert_eq!(
                read,
                render_revenue_window(expected.revenue.clone(), &window)
            );
            let read = vendor_days(&rows, t, s, &window).await.expect("vendors");
            let want =
                crate::dashboard::vendors::render_window(expected.vendors.days.clone(), &window);
            assert_eq!(read, want, "page {page}");
            let dates: BTreeSet<Option<String>> = expected
                .days
                .keys()
                .cloned()
                .map(Some)
                .chain([None])
                .collect();
            for date in dates {
                let read = xz_report(&rows, t, s, date.clone()).await.expect("xz");
                let want = xz_report(&Whole(expected.clone()), t, s, date)
                    .await
                    .expect("xz");
                assert_eq!(read, want, "page {page}");
            }
        });
    }
}

/// The whole-log rollup as a store.
struct Whole(StoredRollups);

impl WholeRollup for Whole {
    async fn load(&self, _: TenantId, _: StoreId) -> Result<StoredRollups, RollupError> {
        Ok(self.0.clone())
    }

    async fn save(&self, _: TenantId, _: StoreId, _: &StoredRollups) -> Result<(), RollupError> {
        Ok(())
    }
}

mod scenario;
