// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a second server changes for a commit
//! ([ADR-0389](../../../../docs/adr/0389-a-server-joins-a-cell-with-one-command.md) decision 6).
//!
//! In a cell of two servers a commit is answered once the standby has it on its disk, and it waits for that
//! without any limit: a statement timeout does not reach it. So when the standby is gone, whoever watches
//! for it also ends the commits that wait. Each caller sees a failure, which is right, since only this disk
//! holds what they wrote, and its connection is free for a read.

use pos_ports::PortError;

use crate::PostgresStore;
use crate::store::{pool_unavailable, unavailable};

/// A condition that is always true, for the statement of a write that may be lost with this server: its
/// commit does not wait for the standby. For what is written on the way to a read, and for the cloud's word
/// on its own health, which must still be written when the standby is gone.
macro_rules! need_not_be_confirmed {
    () => {
        "set_config('synchronous_commit', 'local', true) IS NOT NULL"
    };
}
pub(crate) use need_not_be_confirmed;

impl PostgresStore {
    /// Whether a commit would be answered: true where no standby is asked to confirm, and else while one
    /// is there to do it. While none is, the commits that wait for one are ended by closing their
    /// connections.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn commits_are_confirmed(&self) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "SELECT current_setting('synchronous_standby_names') = '' OR EXISTS ( \
                     SELECT 1 FROM pg_stat_replication \
                     WHERE state = 'streaming' AND sync_state IN ('sync', 'quorum'))",
                &[],
            )
            .await
            .map_err(unavailable)?;
        let confirmed: bool = row.get(0);
        if !confirmed {
            // Terminated and not cancelled: PostgreSQL answers a cancelled wait with success.
            connection
                .execute(
                    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                     WHERE wait_event = 'SyncRep' AND datname = current_database()",
                    &[],
                )
                .await
                .map_err(unavailable)?;
        }
        Ok(confirmed)
    }
}
