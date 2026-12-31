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

use super::counted::{CountedIds, days_to_look_up, id_day, not_counted};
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
    let mut repeated: u64 = 0;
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
        let page = match fold_page(rollups, key, at, &batch, kept_days, false).await {
            Err(RollupError::Conflict(reason)) => {
                tracing::warn!(%tenant, %store_id, %reason, "a rollup pass conflicted; redoing it with every row");
                fold_page(rollups, key, at, &batch, kept_days, true).await?
            }
            folded => folded?,
        };
        voids_dropped = voids_dropped.saturating_add(page.voids_dropped);
        repeated = repeated.saturating_add(page.repeated);
        cursor = Some(last);
        folded = folded.saturating_add(page.folded);
        if batch.len() < page_len {
            break;
        }
    }
    if repeated > 0 {
        tracing::warn!(%tenant, %store_id, repeated, "events that were counted before arrived again and were left out");
    }
    if folded > 0
        && let Some(days) = settings.kept_days
    {
        rollups.prune_kept(tenant, store_id, days).await?;
    }
    Ok(ProjectReport {
        folded,
        repeated,
        voids_dropped,
    })
}

/// Loads what `batch` can touch (or every row), folds the events not counted before, and writes what
/// changed.
async fn fold_page<R: RollupStore>(
    rollups: &R,
    (tenant, store_id): (TenantId, StoreId),
    (loaded_cursor, cursor): (Option<LogPosition>, LogPosition),
    batch: &[EventEnvelope<RawPayload>],
    kept_days: Option<u32>,
    every_row: bool,
) -> Result<ProjectReport, RollupError> {
    let head = rollups.load_head(tenant, store_id).await?;
    let highest = head.highest_event_id;
    let look_up = days_to_look_up(batch, highest);
    let known = if look_up.is_empty() {
        CountedIds::new()
    } else {
        rollups.load_counted(tenant, store_id, &look_up).await?
    };
    let (fresh, counted) = not_counted(batch, &known);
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
    for event in &fresh {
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
    // The first event of a later day closes the day before it, whose rows of ids are then joined.
    let packed = highest
        .map(id_day)
        .filter(|day| after.head.highest_event_id.map(id_day) > Some(*day));
    let changes = RowChanges {
        loaded_cursor,
        cursor,
        newest_date,
        days: Changes::between(&before.days, &after.days),
        bills: Changes::between(&before.bills, &after.bills),
        orders: Changes::between(&before.orders, &after.orders),
        head: after.head,
        counted,
        packed,
    };
    rollups.write_rows(tenant, store_id, &changes).await?;
    let folded = u64::try_from(fresh.len()).unwrap_or(u64::MAX);
    Ok(ProjectReport {
        folded,
        repeated: u64::try_from(batch.len())
            .unwrap_or(u64::MAX)
            .saturating_sub(folded),
        voids_dropped,
    })
}
