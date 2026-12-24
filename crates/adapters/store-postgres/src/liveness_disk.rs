// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The room left on a store's database volume, as its heartbeat says, on its liveness row
//! ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md),
//! migration 0111).

use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};

use crate::config_trees::PostgresConfigTrees;
use crate::store::{pool_unavailable, unavailable};

impl PostgresConfigTrees {
    /// Replaces the disk reading on a store's liveness row with `(free, total)` bytes, stamped
    /// `seen_at_ms`. A store with no row yet is left alone: the heartbeat that came with it creates
    /// the row first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn record_disk_beat(
        &self,
        (tenant, store_id): (TenantId, StoreId),
        seen_at_ms: i64,
        (free_bytes, total_bytes): (i64, i64),
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE store_liveness SET disk_free_bytes = $3, disk_total_bytes = $4, \
                 disk_reported_at = $5 WHERE tenant_id = $1 AND store_id = $2",
                &[
                    &tenant.to_string(),
                    &store_id.to_string(),
                    &free_bytes,
                    &total_bytes,
                    &seen_at_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}
