// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store that persists materialised rollups, as rows
//! ([ADR-0305](../../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)).
//!
//! `store-postgres` keeps it in tables. A test may keep the rollup whole instead ([`WholeRollup`]): its
//! rows are then the rollup split, and a write applies the changes to the split rollup and saves it.

use core::future::Future;
use std::collections::{BTreeMap, BTreeSet};

use pos_cloud_api::paging::{Page, PageRequest};
use pos_ports::event_store::LogPosition;
use pos_proto::ids::{StoreId, TenantId};
use store_postgres::StoreReportedRow;

use super::counted::CountedIds;
use super::{BillRow, Changes, DayRow, OrderRow, RollupHead, RollupRows};
use crate::dashboard::projection::{RollupError, StoredRollups};
use crate::dashboard::rollup::{RollupWindow, window_slice};
use crate::types::StoreRevenue;

/// Which report's figures a day read selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayColumn {
    /// [`DayRow::activity`].
    Activity,
    /// [`DayRow::revenue`].
    Revenue,
    /// [`DayRow::cash`].
    Cash,
    /// [`DayRow::vendors`].
    Vendors,
}

impl DayColumn {
    /// Whether `day` has figures in this column.
    #[must_use]
    pub fn has(self, day: &DayRow) -> bool {
        match self {
            Self::Activity => day.activity.is_some(),
            Self::Revenue => day.revenue.is_some(),
            Self::Cash => day.cash.is_some(),
            Self::Vendors => day.vendors.is_some(),
        }
    }
}

impl RollupWindow {
    /// The window's `from`, `to` and `limit`, for a store that selects its days itself.
    #[must_use]
    pub fn bounds(&self) -> (Option<&str>, Option<&str>, usize) {
        (self.from.as_deref(), self.to.as_deref(), self.limit)
    }
}

/// Which rows a load selects.
#[derive(Debug, Clone, Copy)]
pub enum Select<'a> {
    /// These keys only.
    Keys(&'a BTreeSet<String>),
    /// Every row of the store.
    All,
}

impl Select<'_> {
    fn keeps(self, key: &str) -> bool {
        match self {
            Self::Keys(keys) => keys.contains(key),
            Self::All => true,
        }
    }
}

/// What one pass writes: its cursor and head, and how each kind of row changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowChanges {
    /// Where the last event folded stood when the pass loaded the rows, or `None` where there were none.
    pub loaded_cursor: Option<LogPosition>,
    /// Where the last event folded stands after the pass.
    pub cursor: LogPosition,
    /// The head after the pass.
    pub head: RollupHead,
    /// The newest business date the pass folded, the date an order with no line is kept by.
    pub newest_date: String,
    /// Day rows.
    pub days: Changes<DayRow>,
    /// Kept bills.
    pub bills: Changes<BillRow>,
    /// Kept orders.
    pub orders: Changes<OrderRow>,
    /// The ids the pass counted (ADR-0384).
    pub counted: CountedIds,
    /// The day whose rows of counted ids are joined, if the pass counted the first event of a later one.
    pub packed: Option<i32>,
}

/// A store's kept bills and orders, by id.
pub type KeptRows = (BTreeMap<String, BillRow>, BTreeMap<String, OrderRow>);

/// The store that persists materialised rollups (tables in `store-postgres`; a fake in tests).
///
/// Every row is keyed by `(tenant, store)`, and the tenant is never a request parameter: a `/v1`
/// caller's tenant comes from its authenticated grant, so a caller can only ever read the rollups of
/// a store within its own tenant. Guessing another tenant's `store_id` yields an empty rollup.
pub trait RollupStore: Sync {
    /// Where the last event folded into the store's rows stands, or `None` where it has none. Reads nothing else.
    fn head_cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<Option<LogPosition>, RollupError>> + Send;

    /// The store's head, or the default where it has none.
    fn load_head(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<RollupHead, RollupError>> + Send;

    /// The store's kept bills and orders whose ids `select` names.
    fn load_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> impl Future<Output = Result<KeptRows, RollupError>> + Send;

    /// The store's day rows on the dates `select` names.
    fn load_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> impl Future<Output = Result<BTreeMap<String, DayRow>, RollupError>> + Send;

    /// The ids counted whose day inside them is one of `days` (ADR-0384 decision 2).
    fn load_counted(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        days: &BTreeSet<i32>,
    ) -> impl Future<Output = Result<CountedIds, RollupError>> + Send;

    /// Writes one pass's changes and cursor together, or nothing.
    ///
    /// # Errors
    ///
    /// [`RollupError::Conflict`] when the pass worked from a stale cursor or created a row that
    /// exists but was not loaded; the pass is then redone.
    fn write_rows(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        changes: &RowChanges,
    ) -> impl Future<Output = Result<(), RollupError>> + Send;

    /// The store's days with figures in `column` inside `window`, oldest first.
    fn read_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
        window: &RollupWindow,
    ) -> impl Future<Output = Result<Vec<(String, DayRow)>, RollupError>> + Send;

    /// The store's newest business date with figures in `column`.
    fn newest_day(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
    ) -> impl Future<Output = Result<Option<String>, RollupError>> + Send;

    /// What each of the tenant's active stores took inside `window`, the highest first, a page of
    /// them and how many there are.
    fn revenue_by_store(
        &self,
        tenant: TenantId,
        window: &RollupWindow,
        page: PageRequest,
    ) -> impl Future<Output = Result<Page<StoreRevenue>, RollupError>> + Send;

    /// Deletes the store's kept rows more than `keep_days` business days older than its newest day,
    /// and says how many went.
    fn prune_kept(
        &self,
        _tenant: TenantId,
        _store_id: StoreId,
        _keep_days: u32,
    ) -> impl Future<Output = Result<u64, RollupError>> + Send;

    /// How far one store has reported, or each of the tenant's active ones (ADR-0385 decision 5).
    fn reported(
        &self,
        tenant: TenantId,
        store_id: Option<StoreId>,
        window: &RollupWindow,
    ) -> impl Future<Output = Result<Vec<StoreReportedRow>, RollupError>> + Send;

    /// Makes the store's days in `window` due for a check against the log at once, and says how many
    /// (ADR-0385 decision 9). None, for a store that keeps no checks.
    fn ask_check(
        &self,
        _tenant: TenantId,
        _store_id: StoreId,
        _window: &RollupWindow,
    ) -> impl Future<Output = Result<u64, RollupError>> + Send {
        async { Ok(0) }
    }

    /// Empties the store's rollup, so the next pass folds its log from the start.
    ///
    /// # Errors
    ///
    /// [`RollupError::MonthOutOfLog`], with nothing changed, where events of the store were archived out
    /// of the log and a rebuild would lose their days (ADR-0357).
    fn reset(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<(), RollupError>> + Send;
}

/// A store that keeps the rollup whole, for tests: it is a [`RollupStore`] whose rows are that rollup split.
pub trait WholeRollup: Sync {
    /// Loads a store's rollup, or the default (empty, no cursor) if none exists.
    fn load(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<StoredRollups, RollupError>> + Send;

    /// Keeps a store's rollup.
    fn save(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        rollups: &StoredRollups,
    ) -> impl Future<Output = Result<(), RollupError>> + Send;

    /// What each store took, for a test of the read that compares them. No store, unless it says.
    fn stores_revenue(&self, _tenant: TenantId) -> Vec<StoreRevenue> {
        Vec::new()
    }

    /// How far each store has reported, for a test of what says so. No store, unless it says.
    fn stores_reported(&self, _tenant: TenantId) -> Vec<StoreReportedRow> {
        Vec::new()
    }
}

/// The rows of a rollup kept whole.
async fn rows_of<R: WholeRollup>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
) -> Result<RollupRows, RollupError> {
    Ok(RollupRows::from_stored(
        rollups.load(tenant, store_id).await?,
    ))
}

impl<R: WholeRollup> RollupStore for R {
    async fn head_cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<LogPosition>, RollupError> {
        Ok(self.load(tenant, store_id).await?.cursor)
    }

    async fn load_head(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<RollupHead, RollupError> {
        Ok(rows_of(self, tenant, store_id).await?.head)
    }

    async fn load_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> Result<KeptRows, RollupError> {
        let rows = rows_of(self, tenant, store_id).await?;
        let keep = |key: &String| select.keeps(key);
        Ok((
            rows.bills
                .into_iter()
                .filter(|(key, _)| keep(key))
                .collect(),
            rows.orders
                .into_iter()
                .filter(|(key, _)| keep(key))
                .collect(),
        ))
    }

    async fn load_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> Result<BTreeMap<String, DayRow>, RollupError> {
        let rows = rows_of(self, tenant, store_id).await?;
        Ok(rows
            .days
            .into_iter()
            .filter(|(key, _)| select.keeps(key))
            .collect())
    }

    async fn load_counted(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        days: &BTreeSet<i32>,
    ) -> Result<CountedIds, RollupError> {
        let mut counted = self.load(tenant, store_id).await?.counted;
        counted.retain(|day, _| days.contains(day));
        Ok(counted)
    }

    async fn write_rows(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        changes: &RowChanges,
    ) -> Result<(), RollupError> {
        let stored = self.load(tenant, store_id).await?;
        if changes.loaded_cursor != stored.cursor {
            return Err(RollupError::Conflict("the cursor moved".to_owned()));
        }
        let mut counted = stored.counted.clone();
        for (day, ids) in &changes.counted {
            counted.entry(*day).or_default().extend(ids);
        }
        let mut rows = RollupRows::from_stored(stored);
        rows.head = changes.head.clone();
        changes.days.apply_to(&mut rows.days);
        changes.bills.apply_to(&mut rows.bills);
        changes.orders.apply_to(&mut rows.orders);
        let mut stored = rows.into_stored();
        stored.cursor = Some(changes.cursor);
        stored.counted = counted;
        self.save(tenant, store_id, &stored).await
    }

    async fn read_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
        window: &RollupWindow,
    ) -> Result<Vec<(String, DayRow)>, RollupError> {
        let rows = rows_of(self, tenant, store_id).await?;
        let days = rows
            .days
            .into_iter()
            .filter(|(_, day)| column.has(day))
            .collect();
        let days: Vec<(String, DayRow)> = days;
        Ok(window_slice(days, |(date, _)| date.as_str(), window))
    }

    async fn newest_day(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
    ) -> Result<Option<String>, RollupError> {
        let rows = rows_of(self, tenant, store_id).await?;
        Ok(rows
            .days
            .into_iter()
            .rev()
            .find(|(_, day)| column.has(day))
            .map(|(date, _)| date))
    }

    async fn revenue_by_store(
        &self,
        tenant: TenantId,
        _window: &RollupWindow,
        page: PageRequest,
    ) -> Result<Page<StoreRevenue>, RollupError> {
        let mut stores = self.stores_revenue(tenant);
        let total = u32::try_from(stores.len()).unwrap_or(u32::MAX);
        stores.sort_by_key(|store| core::cmp::Reverse(store.net));
        let at = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
        let rows = stores.into_iter().skip(at(page.offset()));
        Ok(Page::new(rows.take(at(page.limit())).collect(), total))
    }

    async fn reported(
        &self,
        tenant: TenantId,
        store_id: Option<StoreId>,
        _window: &RollupWindow,
    ) -> Result<Vec<StoreReportedRow>, RollupError> {
        let mut stores = self.stores_reported(tenant);
        if let Some(asked) = store_id {
            stores.retain(|row| row.store_id == asked.to_string());
        }
        Ok(stores)
    }

    async fn prune_kept(
        &self,
        _tenant: TenantId,
        _store_id: StoreId,
        _keep_days: u32,
    ) -> Result<u64, RollupError> {
        Ok(0)
    }

    async fn reset(&self, tenant: TenantId, store_id: StoreId) -> Result<(), RollupError> {
        self.save(tenant, store_id, &StoredRollups::default()).await
    }
}
