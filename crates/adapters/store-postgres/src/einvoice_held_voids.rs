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
    /// Whether the invoice is here and only its number, which the vendor gives, is awaited.
    pub waits_for_number: bool,
}

/// How many voids one read of [`PostgresHeldVoids::numbered`] answers.
const NUMBERED_PAGE: i64 = 500;

const COLUMNS: &str =
    "tenant_id, store_id, bill_id, void_event_id, applied_kind, held_at_ms, waits_for_number";

fn from_row(row: &tokio_postgres::Row) -> HeldVoidRow {
    HeldVoidRow {
        tenant_id: row.get(0),
        store_id: row.get(1),
        bill_id: row.get(2),
        void_event_id: row.get(3),
        applied_kind: row.get(4),
        held_at_ms: row.get(5),
        waits_for_number: row.get(6),
    }
}

/// The held voids over a shared pool. Built by
/// [`PostgresStore::einvoice_held_voids`](crate::PostgresStore::einvoice_held_voids).
#[derive(Clone, Debug)]
pub struct PostgresHeldVoids {
    pool: Pool,
}

impl PostgresHeldVoids {
    /// Holds a void. One already held for the bill stays as it is, but for waiting for a number, which
    /// it may start to.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn hold(&self, row: &HeldVoidRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                &format!(
                    "INSERT INTO einvoice_held_voids AS held ({COLUMNS}) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7) \
                     ON CONFLICT (tenant_id, store_id, bill_id) DO UPDATE \
                     SET waits_for_number = true \
                     WHERE excluded.waits_for_number AND NOT held.waits_for_number"
                ),
                &[
                    &row.tenant_id,
                    &row.store_id,
                    &row.bill_id,
                    &row.void_event_id,
                    &row.applied_kind,
                    &row.held_at_ms,
                    &row.waits_for_number,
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
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_held_voids \
                     WHERE tenant_id = $1 AND store_id = $2 AND bill_id = $3"
                ),
                &[&tenant_id, &store_id, &bill_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(from_row))
    }

    /// The store's voids that waited for the number of their invoice and need not any more, because the
    /// vendor gave it or refused the invoice, oldest first and at most [`NUMBERED_PAGE`].
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn numbered(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<Vec<HeldVoidRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_held_voids AS held \
                     WHERE tenant_id = $1 AND store_id = $2 AND waits_for_number \
                     AND EXISTS (SELECT 1 FROM einvoice_submissions AS invoice \
                         WHERE invoice.tenant_id = $1 AND invoice.store_id = $2 \
                         AND invoice.bill_id = held.bill_id \
                         AND invoice.corrects_invoice_number IS NULL \
                         AND (invoice.invoice_number NOT LIKE 'PENDING/%' \
                              OR invoice.state = 'REJECTED')) \
                     ORDER BY held_at_ms, bill_id LIMIT $3"
                ),
                &[&tenant_id, &store_id, &NUMBERED_PAGE],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(from_row).collect())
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
