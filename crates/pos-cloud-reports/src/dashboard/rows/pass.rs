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

use pos_ports::event_store::{EventStore, LogPosition};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{StoreId, TenantId};

use super::keys::{day_keys, kept_ids};
use super::store::{RollupStore, RowChanges, Select};
use super::{Changes, RollupRows};
use crate::dashboard::held_voids;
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

/// The page when nothing says otherwise.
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
    let mut cursor = rollups.head_cursor(tenant, store_id).await?;
    let page_len = usize::try_from(settings.page.get()).unwrap_or(usize::MAX);
    let mut folded: u64 = 0;
    let mut voids_dropped: u64 = 0;
    loop {
        let read = events
            .read_committed(store_id, cursor, settings.page)
            .await?;
        let Some(last) = read.last().map(|event| event.position) else {
            break;
        };
        let batch: Vec<_> = read.into_iter().map(|event| event.envelope).collect();
        let key = (tenant, store_id);
        let at = (cursor, last);
        let kept_days = settings.kept_days;
        let dropped = match fold_page(rollups, key, at, &batch, kept_days, false).await {
            Err(RollupError::Conflict(reason)) => {
                tracing::warn!(%tenant, %store_id, %reason, "a rollup pass conflicted; redoing it with every row");
                fold_page(rollups, key, at, &batch, kept_days, true).await?
            }
            folded => folded?,
        };
        voids_dropped = voids_dropped.saturating_add(dropped);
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
    Ok(ProjectReport {
        folded,
        voids_dropped,
    })
}

/// Loads what `batch` can touch (or every row), folds it, and writes what changed. How many kept voids
/// it let go of.
async fn fold_page<R: RollupStore>(
    rollups: &R,
    (tenant, store_id): (TenantId, StoreId),
    (loaded_cursor, cursor): (Option<LogPosition>, LogPosition),
    batch: &[EventEnvelope<RawPayload>],
    kept_days: Option<u32>,
    every_row: bool,
) -> Result<u64, RollupError> {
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
    let newest_date = batch
        .iter()
        .map(|event| event.business_date.to_string())
        .max()
        .unwrap_or_default();
    if let Some(days) = kept_days {
        held_voids::drop_older(&mut state, &newest_date, days);
    }
    let voids_dropped = state.voids_dropped;
    let after = RollupRows::from_stored(state);
    let changes = RowChanges {
        loaded_cursor,
        cursor,
        newest_date,
        days: Changes::between(&before.days, &after.days),
        bills: Changes::between(&before.bills, &after.bills),
        orders: Changes::between(&before.orders, &after.orders),
        head: after.head,
    };
    rollups.write_rows(tenant, store_id, &changes).await?;
    Ok(voids_dropped)
}
