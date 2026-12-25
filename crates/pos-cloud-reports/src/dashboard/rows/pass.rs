// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One store's projector pass over rows
//! ([ADR-0305](../../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)
//! decisions 2, 3 and 6).
//!
//! The cursor first, and nothing more when no event follows it. Otherwise, page by page: load the
//! head, the kept rows the page names and the days it can touch; compose them; fold the page with
//! [`fold_all`](crate::dashboard::projection::fold_all), the same folds a whole-log fold runs; split
//! the result and write only what changed, with the new cursor. A conflict redoes the page with every
//! row of the store loaded.

use core::num::NonZeroU32;
use std::collections::BTreeMap;

use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{EventId, StoreId, TenantId};

use super::keys::{day_keys, kept_ids};
use super::store::{HeadCursor, RollupStore, RowChanges, Select};
use super::{Changes, RollupRows};
use crate::dashboard::projection::{ProjectReport, RollupError, fold_all};

/// How a pass runs. Both values come from the cloud's configuration (`cloud.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassSettings {
    /// How many events one page reads and one write commits.
    pub page: NonZeroU32,
    /// How many business days kept bills and orders are kept, counted back from the store's newest
    /// day; `None` keeps them all.
    pub kept_days: Option<u32>,
}

/// The page when nothing says otherwise: what the one-blob projector read.
pub const DEFAULT_PAGE: NonZeroU32 = NonZeroU32::MIN.saturating_add(511);

impl Default for PassSettings {
    fn default() -> Self {
        Self {
            page: DEFAULT_PAGE,
            kept_days: None,
        }
    }
}

/// Brings one store's rows up to date. See the module documentation.
///
/// # Errors
///
/// [`RollupError`] if the log or the rows cannot be read or written; a page that conflicts twice
/// is reported as the second conflict. What was written before the failure stays, with its cursor.
pub async fn project_rows<E, R>(
    events: &E,
    rollups: &R,
    (tenant, store_id): (TenantId, StoreId),
    settings: &PassSettings,
) -> Result<ProjectReport, RollupError>
where
    E: EventStore,
    R: RollupStore,
{
    let mut cursor = match rollups.head_cursor(tenant, store_id).await? {
        HeadCursor::At(cursor) => cursor,
        HeadCursor::NoRows => migrate(rollups, tenant, store_id).await?,
    };
    let page_len = usize::try_from(settings.page.get()).unwrap_or(usize::MAX);
    let mut folded: u64 = 0;
    loop {
        let mut query = EventQuery::first(store_id, settings.page);
        if let Some(after) = cursor {
            query = query.after(after);
        }
        let batch = events.read(&query).await?;
        let Some(last) = batch.last().map(|event| event.event_id) else {
            break;
        };
        let key = (tenant, store_id);
        match fold_page(rollups, key, cursor, last, &batch, false).await {
            Err(RollupError::Conflict(reason)) => {
                tracing::warn!(%tenant, %store_id, %reason, "a rollup pass conflicted; redoing it with every row");
                fold_page(rollups, key, cursor, last, &batch, true).await?;
            }
            other => other?,
        }
        cursor = Some(last);
        folded = folded.saturating_add(u64::try_from(batch.len()).unwrap_or(u64::MAX));
        if batch.len() < page_len {
            break;
        }
    }
    if folded > 0
        && let Some(days) = settings.kept_days
    {
        rollups.prune_kept(tenant, store_id, days).await?;
    }
    Ok(ProjectReport { folded })
}

/// Splits a store's old blob into rows, once, and returns its cursor.
async fn migrate<R: RollupStore>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
) -> Result<Option<EventId>, RollupError> {
    let stored = rollups.load(tenant, store_id).await?;
    let cursor = stored.cursor;
    let rows = RollupRows::from_stored(stored);
    let changes = RowChanges {
        loaded_cursor: HeadCursor::NoRows,
        cursor,
        newest_date: rows.days.keys().next_back().cloned().unwrap_or_default(),
        head: rows.head,
        days: Changes::between(&BTreeMap::new(), &rows.days),
        bills: Changes::between(&BTreeMap::new(), &rows.bills),
        orders: Changes::between(&BTreeMap::new(), &rows.orders),
    };
    rollups.write_rows(tenant, store_id, &changes).await?;
    Ok(cursor)
}

/// Loads what `batch` can touch (or every row), folds it, and writes what changed.
async fn fold_page<R: RollupStore>(
    rollups: &R,
    (tenant, store_id): (TenantId, StoreId),
    loaded_cursor: Option<EventId>,
    cursor: EventId,
    batch: &[EventEnvelope<RawPayload>],
    every_row: bool,
) -> Result<(), RollupError> {
    let head = rollups.load_head(tenant, store_id).await?;
    let ids = kept_ids(&head, batch);
    let select = if every_row {
        Select::All
    } else {
        Select::Keys(&ids)
    };
    let (bills, orders) = rollups.load_kept(tenant, store_id, select).await?;
    let mut before = RollupRows {
        head,
        days: BTreeMap::new(),
        bills,
        orders,
    };
    let dates = day_keys(batch, &before);
    let select = if every_row {
        Select::All
    } else {
        Select::Keys(&dates)
    };
    before.days = rollups.load_days(tenant, store_id, select).await?;
    before.drop_empty();

    let mut state = before.clone().into_stored();
    for event in batch {
        fold_all(&mut state, event);
    }
    let after = RollupRows::from_stored(state);
    let changes = RowChanges {
        loaded_cursor: HeadCursor::At(loaded_cursor),
        cursor: Some(cursor),
        newest_date: batch
            .iter()
            .map(|event| event.business_date.to_string())
            .max()
            .unwrap_or_default(),
        days: Changes::between(&before.days, &after.days),
        bills: Changes::between(&before.bills, &after.bills),
        orders: Changes::between(&before.orders, &after.orders),
        head: after.head,
    };
    rollups.write_rows(tenant, store_id, &changes).await
}
