// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The countries a store's release carries and the one published for it, as its heartbeat says, on its
//! liveness row ([ADR-0390](../../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)
//! decision 3).

use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};

use crate::config_trees::PostgresConfigTrees;
use crate::store::{pool_unavailable, unavailable};

impl PostgresConfigTrees {
    /// Replaces the country report on a store's liveness row with `report_json`, stamped `seen_at_ms`. A
    /// store with no row yet is left alone: the heartbeat that came with it creates the row first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn record_country_beat(
        &self,
        (tenant, store_id): (TenantId, StoreId),
        seen_at_ms: i64,
        report_json: &str,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE store_liveness SET country_report = $3::text::jsonb, \
                 country_reported_at = $4 WHERE tenant_id = $1 AND store_id = $2",
                &[
                    &tenant.to_string(),
                    &store_id.to_string(),
                    &report_json,
                    &seen_at_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// The country report on a store's liveness row, as the JSON its heartbeat sent, or `None` where none
    /// ever came: a new store, or an older store server.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn country_report(
        &self,
        (tenant, store_id): (TenantId, StoreId),
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT country_report::text FROM store_liveness \
                 WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.and_then(|row| row.get(0)))
    }
}
