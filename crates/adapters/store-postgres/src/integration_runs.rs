// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What each integration connection last did, over PostgreSQL
//! ([ADR-0270](../../../../docs/adr/0270-each-integration-shows-its-health-and-can-be-tested.md),
//! migration 0110). The adapter keeps only the SQL and hands back tokens and times; `pos-cloud`
//! owns the run types and reads health from them. Tenant scoping is an explicit
//! `WHERE tenant_id = $1`, the migration's policy the second line.

use deadpool_postgres::Pool;
use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// One run as stored: its connection, time and tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationRunRow {
    /// The connection it used (a ULID string).
    pub connection_id: String,
    /// When, in Unix milliseconds.
    pub run_time_ms: i64,
    /// `INTEGRATION_RUN_*`.
    pub kind: String,
    /// `INTEGRATION_RUN_OK` or `INTEGRATION_RUN_ERROR`.
    pub outcome: String,
    /// An `INTEGRATION_REASON_*` token, for an error.
    pub reason: Option<String>,
}

/// The run store over a shared pool. Built by
/// [`PostgresStore::integration_runs`](crate::PostgresStore::integration_runs).
#[derive(Clone, Debug)]
pub struct PostgresIntegrationRuns {
    pool: Pool,
}

impl PostgresIntegrationRuns {
    /// Inserts `run` and drops that connection's runs past the newest `keep`, in one transaction.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails, including
    /// for a connection that no longer exists.
    pub async fn insert(
        &self,
        tenant_id: &str,
        run: &IntegrationRunRow,
        keep: i64,
    ) -> Result<(), PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let tx = connection.transaction().await.map_err(unavailable)?;
        tx.execute(
            "INSERT INTO integration_runs \
             (tenant_id, connection_id, run_time_ms, kind, outcome, reason) \
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                &tenant_id,
                &run.connection_id,
                &run.run_time_ms,
                &run.kind,
                &run.outcome,
                &run.reason,
            ],
        )
        .await
        .map_err(unavailable)?;
        tx.execute(
            "DELETE FROM integration_runs WHERE tenant_id = $1 AND connection_id = $2 \
             AND run_seq NOT IN (SELECT run_seq FROM integration_runs \
             WHERE tenant_id = $1 AND connection_id = $2 \
             ORDER BY run_time_ms DESC, run_seq DESC LIMIT $3)",
            &[&tenant_id, &run.connection_id, &keep],
        )
        .await
        .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)
    }

    /// Every kept run of a tenant's connections, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch(&self, tenant_id: &str) -> Result<Vec<IntegrationRunRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT connection_id, run_time_ms, kind, outcome, reason FROM integration_runs \
                 WHERE tenant_id = $1 ORDER BY run_time_ms DESC, run_seq DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| IntegrationRunRow {
                connection_id: row.get(0),
                run_time_ms: row.get(1),
                kind: row.get(2),
                outcome: row.get(3),
                reason: row.get(4),
            })
            .collect())
    }
}

impl crate::PostgresStore {
    /// The integration run store over this pool (ADR-0270, migration 0110).
    #[must_use]
    pub fn integration_runs(&self) -> PostgresIntegrationRuns {
        PostgresIntegrationRuns {
            pool: self.pool.clone(),
        }
    }
}
