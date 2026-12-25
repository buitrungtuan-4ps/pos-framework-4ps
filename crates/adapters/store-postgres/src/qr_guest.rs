// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest QR read models over PostgreSQL: what each store's till has sold out
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md),
//! migration 0125).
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
}
