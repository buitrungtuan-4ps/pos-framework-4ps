// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How many of a store's paired devices use HTTP and HTTPS, as its heartbeat says, on its liveness
//! row ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md),
//! migration 0113).

use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};

use crate::config_trees::PostgresConfigTrees;
use crate::store::{pool_unavailable, unavailable};

/// One store's device counts, as its last heartbeat reported them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreLanDeviceRow {
    /// The store (a ULID string).
    pub store_id: String,
    /// Devices that last used HTTP.
    pub http: i32,
    /// Devices that last used HTTPS.
    pub https: i32,
    /// Unix ms of the heartbeat that reported them.
    pub reported_at_ms: i64,
}

impl PostgresConfigTrees {
    /// Replaces the device counts on a store's liveness row, stamped `seen_at_ms`. A store with
    /// no row yet is left alone: the heartbeat that came with them creates the row first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn record_store_lan_beat(
        &self,
        (tenant, store_id): (TenantId, StoreId),
        seen_at_ms: i64,
        (http, https): (i32, i32),
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE store_liveness SET lan_http_devices = $3, lan_https_devices = $4, \
                 lan_devices_reported_at = $5 WHERE tenant_id = $1 AND store_id = $2",
                &[
                    &tenant.to_string(),
                    &store_id.to_string(),
                    &http,
                    &https,
                    &seen_at_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// The device counts of every store of the tenant that has reported them.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn store_lan_devices(
        &self,
        tenant: TenantId,
    ) -> Result<Vec<StoreLanDeviceRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT store_id, lan_http_devices, lan_https_devices, lan_devices_reported_at \
                 FROM store_liveness WHERE tenant_id = $1 AND lan_devices_reported_at IS NOT NULL",
                &[&tenant.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoreLanDeviceRow {
                store_id: row.get(0),
                http: row.get::<_, Option<i32>>(1).unwrap_or(0),
                https: row.get::<_, Option<i32>>(2).unwrap_or(0),
                reported_at_ms: row.get(3),
            })
            .collect())
    }
}
