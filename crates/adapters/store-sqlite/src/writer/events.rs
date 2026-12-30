// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Writing events and their chain, and reading them back.

use core::num::NonZeroU32;
use pos_ports::event_store::{ChainAnchor, OutboxPosition, OutboxRecord};
use pos_ports::{PortError, PortName};
use pos_proto::chain::{ChainHash, ChainLink};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{EventId, StoreId};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest as _, Sha256};

use super::{db_error, json_error};
use crate::event_days;

/// Reads a store's chain head for the anchor, without walking the chain.
///
/// Separate from [`verify_chain`] on purpose: publishing the anchor is a hot-ish path at every
/// shift close and does not need the whole walk, and the two answer different questions — this one
/// says *where the chain is*, the other says *whether it is sound*. Conflating them would make
/// every anchor pay for a full verification, and would make a store with a damaged chain unable to
/// publish the very record that proves when the damage began.
pub(super) fn read_chain_anchor(
    conn: &Connection,
    store_id: StoreId,
) -> Result<Option<ChainAnchor>, PortError> {
    let port = PortName::EventStore;
    let found = conn
        .query_row(
            "SELECT seq, hash FROM events
             WHERE store_id = ?1
             ORDER BY seq DESC LIMIT 1",
            params![store_id.to_string()],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|error| db_error(port, error))?;
    Ok(found.map(|(seq, hash)| ChainAnchor {
        seq: u64::try_from(seq).unwrap_or(0),
        head: ChainHash::from_hex(&hash),
        unchained: 0,
    }))
}

/// The `seq` and `hash` of the last record retention deleted for a store, or `None`.
pub(super) fn read_chain_checkpoint(
    conn: &Connection,
    store_id: StoreId,
) -> Result<Option<(u64, ChainHash)>, PortError> {
    let found = conn
        .query_row(
            "SELECT seq, hash FROM chain_checkpoint WHERE store_id = ?1",
            params![store_id.to_string()],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|error| db_error(PortName::EventStore, error))?;
    Ok(found.map(|(seq, hash)| (u64::try_from(seq).unwrap_or(0), ChainHash::from_hex(&hash))))
}

/// A store's chain head: the sequence and hash of its most recent chained record.
///
/// `empty` is a store with no chained records at all — a fresh install, or one whose whole log
/// predates the migration. Its next link is the genesis link, which is what `ChainLink::first`
/// means (ADR-0131).
#[derive(Debug, Clone)]
pub(super) struct ChainHead {
    seq: u64,
    hash: ChainHash,
}

impl ChainHead {
    fn empty() -> Self {
        Self {
            seq: 0,
            hash: ChainHash::genesis(),
        }
    }

    /// The link the next record takes.
    fn next_link(&self) -> ChainLink {
        if self.seq == 0 {
            ChainLink::first()
        } else {
            ChainLink::following(self.seq, self.hash.clone())
        }
    }
}

/// Reads a store's chain head inside the commit transaction.
fn chain_head(tx: &rusqlite::Transaction<'_>, store_id: StoreId) -> Result<ChainHead, PortError> {
    let port = PortName::EventStore;
    let found = tx
        .prepare_cached(
            "SELECT seq, hash FROM events
             WHERE store_id = ?1
             ORDER BY seq DESC LIMIT 1",
        )
        .and_then(|mut statement| {
            statement.query_row(params![store_id.to_string()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
        })
        .optional()
        .map_err(|error| db_error(port, error))?;
    Ok(match found {
        Some((seq, hash)) => ChainHead {
            seq: u64::try_from(seq).unwrap_or(0),
            hash: ChainHash::from_hex(&hash),
        },
        None => ChainHead::empty(),
    })
}

/// Writes a batch of events and their outbox rows, chaining each as it goes (ADR-0131).
///
/// Separate from [`super::commit`] because it is the one part of a commit that carries state across its
/// iterations — the chain head — and reading a transaction that mixes that with four unrelated
/// writes is how the head ends up advanced in the wrong branch.
pub(super) fn write_events(
    tx: &rusqlite::Transaction<'_>,
    events: &[EventEnvelope<RawPayload>],
) -> Result<(), PortError> {
    let port = PortName::EventStore;
    // The chain head, read once per commit rather than once per event (ADR-0131). This is the
    // single-writer thread, so nothing can advance the head between reading it here and writing
    // below — which is the property ADR-0015's design already provided and this now relies on.
    let mut head = match events.first() {
        Some(first) => chain_head(tx, first.store_id)?,
        None => ChainHead::empty(),
    };
    // Compiled once per connection and reused from its statement cache, not once per event: a sale's
    // commit takes about a sixth less time and CPU (measured, docs/capacity-and-reliability.md §1).
    let mut insert_event = tx
        .prepare_cached(
            "INSERT INTO events (store_id, event_id, envelope, seq, prev_hash, hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (store_id, event_id) DO NOTHING",
        )
        .map_err(|error| db_error(port, error))?;
    let mut insert_outbox = tx
        .prepare_cached("INSERT INTO outbox (store_id, envelope, event_type) VALUES (?1, ?2, ?3)")
        .map_err(|error| db_error(port, error))?;

    for envelope in events {
        let store_id = envelope.store_id.to_string();
        let event_id = envelope.event_id.to_string();

        // Stamp, then serialize: the stored JSON and the outbox copy both carry the link, so the
        // cloud verifies the same bytes this store wrote rather than taking its word for them.
        let link = head.next_link();
        // The sequence is `pos-proto`'s (ADR-0133); the digest is this tier's, because the
        // backbone does not link one.
        let hash = envelope
            .chain_hash(&link, |bytes| Sha256::digest(bytes).into())
            .map_err(|error| json_error(port, error))?;
        let stamped = EventEnvelope {
            chain: Some(link.clone()),
            ..envelope.clone()
        };
        let json = serde_json::to_string(&stamped).map_err(|error| json_error(port, error))?;

        // The conflict clause is the idempotency: a stored event_id keeps its row, the incoming copy is
        // discarded without a byte comparison (ADR-0026 §5). Only a genuinely new row gets an outbox
        // entry, so a replay never re-queues an event. It names the id, so a position already taken is
        // an error that fails the commit rather than an event dropped in silence (ADR-0351).
        let inserted = insert_event
            .execute(params![
                store_id,
                event_id,
                json,
                // SQLite stores a signed 64-bit integer, and `seq` counts events in one
                // store's life: the saturating conversion is unreachable in practice and is
                // here rather than an `expect` because a store must not stop trading over it.
                i64::try_from(link.seq).unwrap_or(i64::MAX),
                link.prev_hash.as_str(),
                hash.as_str()
            ])
            .map_err(|error| db_error(port, error))?;
        if inserted > 0 {
            // Only a row that actually landed advances the chain. A duplicate that was ignored
            // must not, or the next event would leave a gap in `seq` and every later verification
            // would report a break that never happened.
            event_days::count(tx, envelope, link.seq, &hash)?;
            head = ChainHead {
                seq: link.seq,
                hash,
            };

            // No depth check here, and no refusal: a deep outbox is a store that has been offline
            // for a while, and refusing its next sale would turn a cloud outage into a closed shop
            // (ADR-0137). The outbox is bounded by the disk, like the log it copies, and the edge
            // warns long before either fills.
            // The type beside the envelope, so a count of one type is an index range (ADR-0264).
            insert_outbox
                .execute(params![store_id, json, envelope.event_type.as_str()])
                .map_err(|error| db_error(port, error))?;
        }
    }
    Ok(())
}

pub(super) fn read(
    conn: &Connection,
    store_id: StoreId,
    after: Option<EventId>,
    limit: NonZeroU32,
) -> Result<Vec<EventEnvelope<RawPayload>>, PortError> {
    let port = PortName::EventStore;
    // The empty string sorts below every canonical 26-character ULID, so a `None` cursor becomes
    // "greater than nothing" — one query, no branch. The bound is exclusive, so paging never repeats.
    let after_key = after.map(|id| id.to_string()).unwrap_or_default();
    let limit = i64::from(limit.get());
    let mut statement = conn
        .prepare_cached(
            "SELECT envelope FROM events
             WHERE store_id = ?1 AND event_id > ?2
             ORDER BY event_id ASC LIMIT ?3",
        )
        .map_err(|error| db_error(port, error))?;
    let rows = statement
        .query_map(params![store_id.to_string(), after_key, limit], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|error| db_error(port, error))?;

    let mut events = Vec::new();
    for row in rows {
        let json = row.map_err(|error| db_error(port, error))?;
        events.push(serde_json::from_str(&json).map_err(|error| json_error(port, error))?);
    }
    Ok(events)
}

pub(super) fn contains(
    conn: &Connection,
    store_id: StoreId,
    event_id: EventId,
) -> Result<bool, PortError> {
    let port = PortName::EventStore;
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM events WHERE store_id = ?1 AND event_id = ?2)",
        params![store_id.to_string(), event_id.to_string()],
        |row| row.get::<_, i64>(0),
    )
    .map(|present| present != 0)
    .map_err(|error| db_error(port, error))
}

pub(super) fn outbox_batch(
    conn: &Connection,
    store_id: StoreId,
    after: OutboxPosition,
    limit: NonZeroU32,
) -> Result<Vec<OutboxRecord>, PortError> {
    let port = PortName::EventStore;
    let after = i64::try_from(after.get()).unwrap_or(i64::MAX);
    let limit = i64::from(limit.get());
    let mut statement = conn
        .prepare_cached(
            "SELECT position, envelope FROM outbox
             WHERE store_id = ?1 AND position > ?2
             ORDER BY position ASC LIMIT ?3",
        )
        .map_err(|error| db_error(port, error))?;
    let rows = statement
        .query_map(params![store_id.to_string(), after, limit], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| db_error(port, error))?;

    let mut records = Vec::new();
    for row in rows {
        let (position, json) = row.map_err(|error| db_error(port, error))?;
        let position = OutboxPosition::new(u64::try_from(position).unwrap_or(0));
        let envelope = serde_json::from_str(&json).map_err(|error| json_error(port, error))?;
        records.push(OutboxRecord { position, envelope });
    }
    Ok(records)
}

pub(super) fn acknowledge(
    conn: &Connection,
    store_id: StoreId,
    through: OutboxPosition,
) -> Result<u64, PortError> {
    let port = PortName::EventStore;
    let through = i64::try_from(through.get()).unwrap_or(i64::MAX);
    let removed = conn
        .prepare_cached("DELETE FROM outbox WHERE store_id = ?1 AND position <= ?2")
        .and_then(|mut statement| statement.execute(params![store_id.to_string(), through]))
        .map_err(|error| db_error(port, error))?;
    Ok(u64::try_from(removed).unwrap_or(u64::MAX))
}
