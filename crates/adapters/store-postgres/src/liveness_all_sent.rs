// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Up to when a store has sent everything it had committed, on its liveness row
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 4).

use pos_ports::PortError;
use pos_proto::ids::{EventId, StoreId, TenantId};

use crate::config_trees::PostgresConfigTrees;
use crate::store::{pool_unavailable, unavailable};

impl PostgresConfigTrees {
    /// Records that by `until_ms` the store had sent all it had committed, `last_event_id` the last of it,
    /// with that event's position, which the reports' cursor is held against. Nothing changes where the log
    /// does not hold the event, unless it is the one recorded before (its month may be archived since), or
    /// where a later instant is recorded. A store that has committed nothing names no event, and is taken
    /// at its word only while the log holds none of it.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn record_all_sent(
        &self,
        (tenant, store_id): (TenantId, StoreId),
        until_ms: i64,
        last_event_id: Option<EventId>,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "WITH held AS (SELECT (SELECT max(position) FROM events \
                     WHERE store_id = $2 AND event_id = $4) AS position) \
                 UPDATE store_liveness l SET all_sent_until = $3, all_sent_event_id = $4, \
                     all_sent_position = COALESCE(held.position, l.all_sent_position, 0) \
                 FROM held WHERE l.tenant_id = $1 AND l.store_id = $2 \
                   AND $3 >= COALESCE(l.all_sent_until, 0) \
                   AND CASE WHEN $4::text IS NULL \
                       THEN NOT EXISTS (SELECT 1 FROM store_log_heads h \
                           WHERE h.store_id = $2 AND h.highest_event_id IS NOT NULL) \
                       ELSE held.position IS NOT NULL OR l.all_sent_event_id = $4 END",
                &[
                    &tenant.to_string(),
                    &store_id.to_string(),
                    &until_ms,
                    &last_event_id.map(|id| id.to_string()),
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}
