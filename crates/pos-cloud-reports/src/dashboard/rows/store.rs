// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store that persists materialised rollups, as rows
//! ([ADR-0305](../../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)).
//!
//! [`RollupStore::load`] and [`RollupStore::save`] are the one-blob shape of ADR-0036, kept so a
//! store's old blob can be read once to migrate it. Every row method has a default over them, so a
//! store that keeps one blob (a fake in tests) is a row store too: its rows are its blob split, and
//! a write applies the changes to the split blob and saves it whole. `store-postgres` overrides each
//! with its tables.

use core::future::Future;
use std::collections::{BTreeMap, BTreeSet};

use pos_proto::ids::{EventId, StoreId, TenantId};

use super::{BillRow, Changes, DayRow, OrderRow, RollupHead, RollupRows};
use crate::dashboard::projection::{RollupError, StoredRollups};
use crate::dashboard::rollup::{RollupWindow, window_slice};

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

/// Where a store's rows stand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeadCursor {
    /// It has no rows yet: its blob, if any, is not migrated.
    #[default]
    NoRows,
    /// Its rows reflect the log up to this event, or none.
    At(Option<EventId>),
}

/// What one pass writes: its cursor and head, and how each kind of row changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowChanges {
    /// Where the rows stood when the pass loaded them.
    pub loaded_cursor: HeadCursor,
    /// The cursor after the pass.
    pub cursor: Option<EventId>,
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
}

/// A store's kept bills and orders, by id.
pub type KeptRows = (BTreeMap<String, BillRow>, BTreeMap<String, OrderRow>);

/// The store that persists materialised rollups (tables in `store-postgres`; a fake in tests).
///
/// Every row is keyed by `(tenant, store)`, and the tenant is never a request parameter: a `/v1`
/// caller's tenant comes from its authenticated grant, so a caller can only ever read the rollups of
/// a store within its own tenant. Guessing another tenant's `store_id` yields an empty rollup.
pub trait RollupStore: Sync {
    /// Loads a store's one-blob rollup (ADR-0036), or the default (empty, no cursor) if none exists.
    fn load(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<StoredRollups, RollupError>> + Send;

    /// Persists a store's one-blob rollup.
    fn save(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        rollups: &StoredRollups,
    ) -> impl Future<Output = Result<(), RollupError>> + Send;

    /// Where the store's rows stand. Reads nothing else.
    fn head_cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<HeadCursor, RollupError>> + Send {
        async move { Ok(HeadCursor::At(self.load(tenant, store_id).await?.cursor)) }
    }

    /// The store's head, or the default where it has none.
    fn load_head(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<RollupHead, RollupError>> + Send {
        async move { Ok(self.rows(tenant, store_id).await?.head) }
    }

    /// The store's kept bills and orders whose ids `select` names.
    fn load_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> impl Future<Output = Result<KeptRows, RollupError>> + Send {
        async move {
            let rows = self.rows(tenant, store_id).await?;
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
    }

    /// The store's day rows on the dates `select` names.
    fn load_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> impl Future<Output = Result<BTreeMap<String, DayRow>, RollupError>> + Send {
        async move {
            let rows = self.rows(tenant, store_id).await?;
            Ok(rows
                .days
                .into_iter()
                .filter(|(key, _)| select.keeps(key))
                .collect())
        }
    }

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
    ) -> impl Future<Output = Result<(), RollupError>> + Send {
        async move {
            let stored = self.load(tenant, store_id).await?;
            if changes.loaded_cursor != HeadCursor::At(stored.cursor) {
                return Err(RollupError::Conflict("the cursor moved".to_owned()));
            }
            let mut rows = RollupRows::from_stored(stored);
            rows.head = changes.head.clone();
            changes.days.apply_to(&mut rows.days);
            changes.bills.apply_to(&mut rows.bills);
            changes.orders.apply_to(&mut rows.orders);
            let mut stored = rows.into_stored();
            stored.cursor = changes.cursor;
            self.save(tenant, store_id, &stored).await
        }
    }

    /// The store's days with figures in `column` inside `window`, oldest first.
    fn read_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
        window: &RollupWindow,
    ) -> impl Future<Output = Result<Vec<(String, DayRow)>, RollupError>> + Send {
        async move {
            let rows = self.rows(tenant, store_id).await?;
            let days = rows
                .days
                .into_iter()
                .filter(|(_, day)| column.has(day))
                .collect();
            let days: Vec<(String, DayRow)> = days;
            Ok(window_slice(days, |(date, _)| date.as_str(), window))
        }
    }

    /// The store's newest business date with figures in `column`.
    fn newest_day(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
    ) -> impl Future<Output = Result<Option<String>, RollupError>> + Send {
        async move {
            let rows = self.rows(tenant, store_id).await?;
            Ok(rows
                .days
                .into_iter()
                .rev()
                .find(|(_, day)| column.has(day))
                .map(|(date, _)| date))
        }
    }

    /// Deletes the store's kept rows more than `keep_days` business days older than its newest day,
    /// and says how many went. The blob default keeps everything: a blob is not pruned by row.
    fn prune_kept(
        &self,
        _tenant: TenantId,
        _store_id: StoreId,
        _keep_days: u32,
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
    ) -> impl Future<Output = Result<(), RollupError>> + Send {
        async move { self.save(tenant, store_id, &StoredRollups::default()).await }
    }

    /// The store's blob, split: what every default reads.
    #[doc(hidden)]
    fn rows(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<RollupRows, RollupError>> + Send {
        async move { Ok(RollupRows::from_stored(self.load(tenant, store_id).await?)) }
    }
}
