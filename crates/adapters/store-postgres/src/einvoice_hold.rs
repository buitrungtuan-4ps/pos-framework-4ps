// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The hold on e-invoices after a recovery
//! ([ADR-0388](../../../../docs/adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md)
//! decision 8).
//!
//! A database recovered to an earlier minute does not know the last corrections it numbered, so it would
//! give their numbers out again. `deploy/recovery/restore.sh` writes the one row of `einvoice_hold` before
//! the cloud starts. While it is there [`PostgresEInvoiceSubmissions`](crate::PostgresEInvoiceSubmissions)
//! has nothing due and gives no last number, and the symbol ledger records no new symbol. An operator
//! releases it, naming the provider's last number where the provider knows a higher one.

use deadpool_postgres::Pool;
use pos_ports::{PortError, PortName};

use crate::store::{pool_unavailable, unavailable};

/// The last number the cloud knows under a tenant's correction symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorrectionNumberRow {
    /// The tenant.
    pub tenant_id: String,
    /// The correction symbol.
    pub symbol: String,
    /// The last number given under it, such as `1C26MAZ/00000042`, or `None` before the first.
    pub last_number: Option<String>,
}

/// The hold over a shared pool. Built by [`PostgresStore::einvoice_hold`](crate::PostgresStore::einvoice_hold).
#[derive(Clone, Debug)]
pub struct PostgresEInvoiceHold {
    pool: Pool,
}

/// What a caller is told while the hold stands.
pub(crate) fn held() -> PortError {
    PortError::unavailable(
        PortName::EventStore,
        "e-invoices are held after a recovery until an operator releases them (ADR-0388)",
    )
}

impl PostgresEInvoiceHold {
    /// Why e-invoices are held, or `None` when they are not.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn reason(&self) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt("SELECT reason FROM einvoice_hold", &[])
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// Every tenant's correction symbols, each with the last number the cloud knows under it.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn correction_numbers(&self) -> Result<Vec<CorrectionNumberRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT s.tenant_id, s.symbol, greatest(f.last_number, \
                     (SELECT max(e.invoice_number) FROM einvoice_submissions e \
                      WHERE e.tenant_id = s.tenant_id AND e.invoice_number LIKE s.symbol || '/%')) \
                 FROM einvoice_symbols s LEFT JOIN einvoice_number_floors f \
                     ON f.tenant_id = s.tenant_id AND f.symbol = s.symbol \
                 WHERE s.store_id IS NULL ORDER BY s.tenant_id, s.symbol",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CorrectionNumberRow {
                tenant_id: row.get(0),
                symbol: row.get(1),
                last_number: row.get(2),
            })
            .collect())
    }

    /// Ends the hold. `provider_last` names, for a symbol the provider holds a higher number under, that
    /// number: the next correction follows it. All of it is written or none.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or a write fails.
    pub async fn release(&self, provider_last: &[CorrectionNumberRow]) -> Result<(), PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        for row in provider_last {
            transaction
                .execute(
                    "INSERT INTO einvoice_number_floors (tenant_id, symbol, last_number) \
                     VALUES ($1, $2, $3) ON CONFLICT (tenant_id, symbol) DO UPDATE \
                     SET last_number = greatest(einvoice_number_floors.last_number, EXCLUDED.last_number)",
                    &[&row.tenant_id, &row.symbol, &row.last_number],
                )
                .await
                .map_err(unavailable)?;
        }
        transaction
            .execute("DELETE FROM einvoice_hold", &[])
            .await
            .map_err(unavailable)?;
        transaction.commit().await.map_err(unavailable)
    }
}

impl crate::PostgresStore {
    /// The hold on e-invoices after a recovery, over this pool.
    #[must_use]
    pub fn einvoice_hold(&self) -> PostgresEInvoiceHold {
        PostgresEInvoiceHold::new(self.pool.clone())
    }
}

impl PostgresEInvoiceHold {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }
}
