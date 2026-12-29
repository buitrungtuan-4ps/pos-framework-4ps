// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which stores' events arrived late: below an id of theirs the log already held (ADR-0349 decision 6).

use pos_ports::PortError;

use crate::store::{PostgresStore, pool_unavailable, unavailable};

/// One store whose events arrived late.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LateEventsRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// How many of its events have arrived late, ever.
    pub late_events: i64,
    /// When the last of them arrived, in Unix milliseconds.
    pub last_late_ms: i64,
}

impl PostgresStore {
    /// The stores with an event that arrived late at or after `since_ms`, by tenant and store.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn late_events_since(&self, since_ms: i64) -> Result<Vec<LateEventsRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, late_events, \
                        floor(extract(epoch FROM last_late_time) * 1000)::bigint \
                 FROM store_log_heads \
                 WHERE last_late_time >= to_timestamp($1::bigint::double precision / 1000.0) \
                 ORDER BY tenant_id, store_id",
                &[&since_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| LateEventsRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                late_events: row.get(2),
                last_late_ms: row.get(3),
            })
            .collect())
    }
}
