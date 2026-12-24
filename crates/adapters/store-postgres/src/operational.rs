// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Operational records kept for a configured time
//! ([ADR-0282](../../../../docs/adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)
//! decision 6): alerts resolved and console sessions expired before a cutoff are deleted. Open
//! alerts and live sessions are never touched. Run by the trusted pool-owner connection, across
//! tenants, like the alert store itself.

use pos_ports::PortError;

use crate::store::{PostgresStore, pool_unavailable, unavailable};

impl PostgresStore {
    /// Deletes alerts resolved before `cutoff_ms` and console sessions that expired before it,
    /// answering how many of each went.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn prune_operational(&self, cutoff_ms: i64) -> Result<(u64, u64), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let alerts = connection
            .execute(
                "DELETE FROM alerts WHERE resolved_at IS NOT NULL AND resolved_at < $1",
                &[&cutoff_ms],
            )
            .await
            .map_err(unavailable)?;
        let sessions = connection
            .execute(
                "DELETE FROM admin_sessions WHERE expires_at < $1",
                &[&cutoff_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok((alerts, sessions))
    }
}
