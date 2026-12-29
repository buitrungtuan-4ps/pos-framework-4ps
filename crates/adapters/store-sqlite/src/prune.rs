// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Deleting the events a store no longer has to keep (ADR-0145).

use pos_ports::{PortError, PortName};
use pos_proto::ids::StoreId;
use pos_proto::time::Timestamp;

use crate::store::SqliteStore;
use crate::writer::Command;

/// How many events one retention chunk deletes before handing the writer thread back: about the
/// cost of one ordinary write, as [`crate::writer::CHAIN_CHUNK`] is for the chain walk.
const PRUNE_CHUNK: u32 = 2_000;

impl SqliteStore {
    /// Deletes this store's events that are synced and older than `before`, oldest first, and
    /// returns how many went ([ADR-0145](../../../../docs/adr/0145-the-edge-keeps-events-until-synced-and-n-days-old.md)).
    ///
    /// Inherent, like [`Self::verify_chain`]: it is housekeeping a store does to itself, not a
    /// capability the port's callers need, and no other adapter keeps a chained log to prune.
    ///
    /// `before` is the caller's whole judgement of age *and* of what is still open. This method
    /// adds the two rules only the store can apply: an event the link has not acknowledged stays,
    /// and the chain head stays. Deletion is a prefix in commit order, in chunks of
    /// [`PRUNE_CHUNK`], each its own transaction on the writer thread, so a sale waits at most one
    /// chunk; the checkpoint moves in the same transaction as each delete.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached; whatever was deleted before the
    /// failure stays deleted, with its checkpoint.
    pub async fn prune_events(
        &self,
        store_id: StoreId,
        before: Timestamp,
    ) -> Result<u64, PortError> {
        let mut total: u64 = 0;
        loop {
            let chunk = self
                .ask(PortName::EventStore, move |reply| Command::PruneEvents {
                    store_id,
                    before,
                    limit: PRUNE_CHUNK,
                    reply,
                })
                .await?;
            total = total.saturating_add(chunk.deleted);
            if !chunk.more {
                return Ok(total);
            }
        }
    }
}
