// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store checking its own hash chain at startup
//! ([ADR-0131](../../../../docs/adr/0131-a-chained-event-log.md)), apart from `store.rs`, which is
//! at its size limit.

use pos_ports::{PortError, PortName};
use pos_proto::chain::ChainStatus;
use pos_proto::ids::StoreId;

use crate::store::SqliteStore;
use crate::writer::{CHAIN_CHUNK, ChainChunk, ChainCursor, Command};

impl SqliteStore {
    /// Walks this store's hash chain and reports the first break
    /// ([ADR-0131](../../../../docs/adr/0131-a-chained-event-log.md)).
    ///
    /// Inherent rather than on `EventStore`, because it is a diagnostic a store runs on itself at
    /// startup and not a capability every caller of the port needs. It reads with no internet, per
    /// [ADR-0001](../../../../docs/adr/0001-offline-first-store-autonomy.md): a store that cannot
    /// reach the cloud must still be able to detect its own corruption.
    ///
    /// A break is a **report**, not a refusal. Nothing here stops the store trading — a till that
    /// refused to sell because yesterday's log is damaged would turn a record-keeping fault into a
    /// closed shop, which is the worse failure.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached.
    pub async fn verify_chain(&self, store_id: StoreId) -> Result<ChainStatus, PortError> {
        // A loop of bounded commands rather than one long one. The walk is a read, but it is
        // served by the single writer thread (ADR-0015), so a whole-log walk in one command would
        // hold that thread for as long as the walk takes — nearly four seconds at ninety days of
        // trading, sixteen at a year — and every sale queued behind it would wait. Chunked, the
        // worst a bill can be delayed is one chunk, and the chain is still checked link by link
        // across the whole log: `ChainCursor` carries the hash across each boundary.
        // From the retention checkpoint when there is one (ADR-0145): the records before it were
        // deleted on purpose, and the first kept record must link to the last deleted one.
        let checkpoint = self
            .ask(PortName::EventStore, move |reply| {
                Command::ChainCheckpoint { store_id, reply }
            })
            .await?;
        let mut cursor = checkpoint.map_or_else(ChainCursor::start, |(seq, hash)| {
            ChainCursor::resume(seq, hash)
        });
        loop {
            let chunk = self
                .ask(PortName::EventStore, {
                    let cursor = cursor.clone();
                    move |reply| Command::VerifyChainChunk {
                        store_id,
                        cursor,
                        limit: CHAIN_CHUNK,
                        reply,
                    }
                })
                .await?;
            match chunk {
                ChainChunk::Finished(status) => return Ok(status),
                ChainChunk::More(next) => cursor = next,
            }
        }
    }
}
