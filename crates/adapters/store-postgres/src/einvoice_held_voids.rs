// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The voids that reached the cloud before their bill's invoice, over PostgreSQL
//! ([ADR-0349](../../../../docs/adr/0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md)
//! decision 5). The adapter keeps only the SQL; `pos-cloud` owns the rule.

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// One held void.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldVoidRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store that voided the bill.
    pub store_id: String,
    /// The voided bill.
    pub bill_id: String,
    /// The `billing.bill.voided` event's id.
    pub void_event_id: String,
    /// `ADJUSTMENT` or `REPLACEMENT`, where the store wrote the kind it applied.
    pub applied_kind: Option<String>,
    /// When it was held, in Unix milliseconds.
    pub held_at_ms: i64,
}

/// The held voids over a shared pool. Built by
/// [`PostgresStore::einvoice_held_voids`](crate::PostgresStore::einvoice_held_voids).
#[derive(Clone, Debug)]
pub struct PostgresHeldVoids {
    pool: Pool,
}

impl PostgresHeldVoids {
    /// Holds a void. One already held for the bill stays as it is.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn hold(&self, row: &HeldVoidRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO einvoice_held_voids \
                     (tenant_id, store_id, bill_id, void_event_id, applied_kind, held_at_ms) \
                 VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT (tenant_id, store_id, bill_id) DO NOTHING",
                &[
                    &row.tenant_id,
                    &row.store_id,
                    &row.bill_id,
                    &row.void_event_id,
                    &row.applied_kind,
                    &row.held_at_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// The void held for a bill, if any.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn held(
        &self,
        tenant_id: &str,
        store_id: &str,
        bill_id: &str,
    ) -> Result<Option<HeldVoidRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT tenant_id, store_id, bill_id, void_event_id, applied_kind, held_at_ms \
                 FROM einvoice_held_voids \
                 WHERE tenant_id = $1 AND store_id = $2 AND bill_id = $3",
                &[&tenant_id, &store_id, &bill_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| HeldVoidRow {
            tenant_id: row.get(0),
            store_id: row.get(1),
            bill_id: row.get(2),
            void_event_id: row.get(3),
            applied_kind: row.get(4),
            held_at_ms: row.get(5),
        }))
    }

    /// Lets go of the void held for a bill, once it is applied.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn release(
        &self,
        tenant_id: &str,
        store_id: &str,
        bill_id: &str,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "DELETE FROM einvoice_held_voids \
                 WHERE tenant_id = $1 AND store_id = $2 AND bill_id = $3",
                &[&tenant_id, &store_id, &bill_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}

impl crate::PostgresStore {
    /// The voids waiting for their bill's invoice, over this pool.
    #[must_use]
    pub fn einvoice_held_voids(&self) -> PostgresHeldVoids {
        PostgresHeldVoids {
            pool: self.pool.clone(),
        }
    }
}
