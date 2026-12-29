// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest QR read models over PostgreSQL: what each store's till has sold out
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md),
//! migration 0125), and each table's shared counters
//! ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md),
//! migration 0129).
//!
//! This adapter keeps only the SQL and returns plain rows; `pos-cloud` implements its seams over
//! it. Every query names its tenant, the same posture as the order queue.

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// One sold-out mark as the table keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoldOutMarkRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store whose till marked it.
    pub store_id: String,
    /// The item.
    pub menu_item_id: String,
    /// Whether it is sold out now (`false` is a restore).
    pub sold_out: bool,
    /// The envelope's `chain_seq`, when it had one.
    pub chain_seq: Option<i64>,
    /// The envelope's `event_time`, in Unix milliseconds.
    pub event_time_ms: i64,
    /// The envelope's `event_id`.
    pub event_id: String,
}

/// Keeps a mark unless the row holds a newer one: by `chain_seq` where both have one and they
/// differ, else by time and then id, compared byte-wise (`COLLATE "C"`) as `pos-cloud` compares
/// them.
const RECORD_MARK: &str = "INSERT INTO qr_sold_out \
     (tenant_id, store_id, menu_item_id, sold_out, chain_seq, event_time_ms, event_id) \
     VALUES ($1, $2, $3, $4, $5, $6, $7) \
     ON CONFLICT (tenant_id, store_id, menu_item_id) DO UPDATE SET \
       sold_out = EXCLUDED.sold_out, chain_seq = EXCLUDED.chain_seq, \
       event_time_ms = EXCLUDED.event_time_ms, event_id = EXCLUDED.event_id, updated_at = now() \
     WHERE CASE \
       WHEN EXCLUDED.chain_seq IS NOT NULL AND qr_sold_out.chain_seq IS NOT NULL \
            AND EXCLUDED.chain_seq <> qr_sold_out.chain_seq \
         THEN EXCLUDED.chain_seq > qr_sold_out.chain_seq \
       ELSE (EXCLUDED.event_time_ms, EXCLUDED.event_id COLLATE \"C\") \
            > (qr_sold_out.event_time_ms, qr_sold_out.event_id COLLATE \"C\") \
     END";

/// One table's counter row: whose table and which budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableCountKey<'a> {
    /// The tenant.
    pub tenant_id: &'a str,
    /// The store.
    pub store_id: &'a str,
    /// The table.
    pub table_id: &'a str,
    /// `orders` or `reads`.
    pub budget: &'a str,
}

/// A counter row's window: its length, when its current window began, and the two counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableCountRow {
    /// The window length, in milliseconds.
    pub window_ms: i64,
    /// When the current window began, in Unix milliseconds.
    pub current_start_ms: i64,
    /// Requests in the current window.
    pub current_count: i32,
    /// Requests in the window before it.
    pub previous_count: i32,
}

/// Adds one to a counter row in the window starting at `$6` of length `$5`: the same window adds to
/// the current count (as does an earlier one, from a replica whose clock is behind), the next one
/// moves the current count to the previous, and another length or a later window starts over.
///
/// Only while the row's estimate is under the limit `$8`: the `WHERE` is `qr_http::limit::estimate` in
/// `pos-cloud`, `$7` being how much of the previous window the sliding one still covers, and it is
/// read under the row's lock, so requests at the same moment are counted one after another.
const TAKE_COUNT: &str = "INSERT INTO qr_table_counts AS t \
     (tenant_id, store_id, table_id, budget, window_ms, current_start_ms, current_count, previous_count) \
     VALUES ($1, $2, $3, $4, $5, $6, 1, 0) \
     ON CONFLICT (tenant_id, store_id, table_id, budget) DO UPDATE SET \
       previous_count = CASE \
         WHEN t.window_ms <> EXCLUDED.window_ms THEN 0 \
         WHEN EXCLUDED.current_start_ms <= t.current_start_ms THEN t.previous_count \
         WHEN EXCLUDED.current_start_ms = t.current_start_ms + t.window_ms THEN t.current_count \
         ELSE 0 END, \
       current_count = CASE \
         WHEN t.window_ms = EXCLUDED.window_ms AND EXCLUDED.current_start_ms <= t.current_start_ms \
           THEN t.current_count + 1 \
         ELSE 1 END, \
       current_start_ms = CASE \
         WHEN t.window_ms = EXCLUDED.window_ms AND EXCLUDED.current_start_ms <= t.current_start_ms \
           THEN t.current_start_ms \
         ELSE EXCLUDED.current_start_ms END, \
       window_ms = EXCLUDED.window_ms \
     WHERE CASE \
         WHEN t.window_ms <> EXCLUDED.window_ms THEN 0 \
         WHEN EXCLUDED.current_start_ms <= t.current_start_ms \
           THEN t.current_count + (t.previous_count * $7::bigint + t.window_ms - 1) / t.window_ms \
         WHEN EXCLUDED.current_start_ms = t.current_start_ms + t.window_ms \
           THEN (t.current_count * $7::bigint + t.window_ms - 1) / t.window_ms \
         ELSE 0 END < $8::bigint";

/// The guest QR read models over a shared pool. Built by
/// [`PostgresStore::qr_guest`](crate::PostgresStore::qr_guest).
#[derive(Clone, Debug)]
pub struct PostgresQrGuest {
    pool: Pool,
}

impl PostgresQrGuest {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// The pool, for the other guest tables' SQL (`qr_progress.rs`).
    pub(crate) const fn pool(&self) -> &Pool {
        &self.pool
    }

    /// Keeps each mark that is newer than the one held for its store and item, in one transaction.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached; nothing is kept then.
    pub async fn record_sold_out(&self, marks: &[SoldOutMarkRow]) -> Result<(), PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let statement = transaction
            .prepare_cached(RECORD_MARK)
            .await
            .map_err(unavailable)?;
        for mark in marks {
            transaction
                .execute(
                    &statement,
                    &[
                        &mark.tenant_id,
                        &mark.store_id,
                        &mark.menu_item_id,
                        &mark.sold_out,
                        &mark.chain_seq,
                        &mark.event_time_ms,
                        &mark.event_id,
                    ],
                )
                .await
                .map_err(unavailable)?;
        }
        transaction.commit().await.map_err(unavailable)
    }

    /// The items `store_id`'s till has sold out now.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn sold_out_items(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<Vec<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT menu_item_id FROM qr_sold_out \
                 WHERE tenant_id = $1 AND store_id = $2 AND sold_out",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    /// A table's counter row, or `None` when it has none.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn table_count(
        &self,
        key: &TableCountKey<'_>,
    ) -> Result<Option<TableCountRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT window_ms, current_start_ms, current_count, previous_count \
                 FROM qr_table_counts \
                 WHERE tenant_id = $1 AND store_id = $2 AND table_id = $3 AND budget = $4",
                &[&key.tenant_id, &key.store_id, &key.table_id, &key.budget],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| TableCountRow {
            window_ms: row.get(0),
            current_start_ms: row.get(1),
            current_count: row.get(2),
            previous_count: row.get(3),
        }))
    }

    /// Adds one to a table's counter at `now_ms` in windows of `window_ms` if that keeps it within
    /// `limit`, in one statement. Returns whether it did.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn take_table_count(
        &self,
        key: &TableCountKey<'_>,
        now_ms: i64,
        window_ms: i64,
        limit: u32,
    ) -> Result<bool, PortError> {
        if limit == 0 {
            return Ok(false);
        }
        let window_ms = window_ms.max(1);
        let start = now_ms.saturating_sub(now_ms.rem_euclid(window_ms));
        let covered = window_ms.saturating_sub(now_ms.saturating_sub(start));
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let taken = connection
            .execute(
                TAKE_COUNT,
                &[
                    &key.tenant_id,
                    &key.store_id,
                    &key.table_id,
                    &key.budget,
                    &window_ms,
                    &start,
                    &covered,
                    &i64::from(limit),
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(taken == 1)
    }
}
