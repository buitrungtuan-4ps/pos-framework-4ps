// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The chain walk: one bounded chunk of a store's chained event log, checked for the first break
//! ([ADR-0131](../../../../../docs/adr/0131-a-chained-event-log.md)).

use pos_ports::{PortError, PortName};
use pos_proto::chain::{ChainBreak, ChainHash, ChainLink, ChainStatus};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::StoreId;
use rusqlite::{Connection, params};
use sha2::{Digest as _, Sha256};

use super::{ChainChunk, ChainCursor, db_error, json_error};

/// Walks up to `limit` records of a store's chain from `cursor`, and reports the first break.
///
/// Reads by `seq`, not by `event_id` ([ADR-0131](../../../../docs/adr/0131-a-chained-event-log.md)
/// decision 6): a walk ordered by ULID would re-link itself the moment two transactions
/// interleaved, and report a break that never happened.
pub(super) fn verify_chain_chunk(
    conn: &Connection,
    store_id: StoreId,
    cursor: &ChainCursor,
    limit: u32,
) -> Result<ChainChunk, PortError> {
    let port = PortName::EventStore;

    // One row beyond the limit, so the chunk can tell "the log continues" from "the log ends
    // here" without a second query. The extra row is inspected for neither hash nor content; it
    // only answers whether to come back.
    let window = i64::from(limit).saturating_add(1);
    let mut statement = window_statement(conn)?;
    let mut rows = statement
        .query(params![
            store_id.to_string(),
            i64::try_from(cursor.after_seq).unwrap_or(i64::MAX),
            window,
        ])
        .map_err(|error| db_error(port, error))?;

    // A store's first record is `seq` 1, and a resumed walk follows the record before it, so a gap at
    // the start or across a chunk boundary is found like any other.
    let mut previous = cursor.expect_prev.clone();
    let mut checked: u64 = cursor.checked;
    let mut walked: u32 = 0;
    let mut last_seq = cursor.after_seq;
    while let Some(row) = rows.next().map_err(|error| db_error(port, error))? {
        if walked == limit {
            // The look-ahead row: the log continues past this chunk. Hand the thread back.
            return Ok(ChainChunk::More(ChainCursor {
                after_seq: last_seq,
                expect_prev: previous,
                checked,
            }));
        }
        let row = ChainRow::read(row, port)?;
        if let Some(broken) = chain_break(&row, last_seq.saturating_add(1), &previous, port)? {
            return Ok(ChainChunk::Finished(broken));
        }

        previous = ChainHash::from_hex(&row.stored_hash);
        checked = checked.saturating_add(1);
        walked = walked.saturating_add(1);
        last_seq = row.seq;
    }

    // Fewer rows than the window, so this is the end of the log rather than the end of a chunk.
    Ok(ChainChunk::Finished(ChainStatus::Intact {
        checked,
        unchained: 0,
        head: if checked == 0 { None } else { Some(previous) },
    }))
}

/// One chained row as stored: its position, the hash it links to, its own hash, and its envelope.
struct ChainRow {
    seq: u64,
    prev_hash: String,
    stored_hash: String,
    envelope_json: String,
}

impl ChainRow {
    fn read(row: &rusqlite::Row<'_>, port: PortName) -> Result<Self, PortError> {
        Ok(Self {
            seq: u64::try_from(row.get::<_, i64>(0).map_err(|e| db_error(port, e))?).unwrap_or(0),
            prev_hash: row.get(1).map_err(|error| db_error(port, error))?,
            stored_hash: row.get(2).map_err(|error| db_error(port, error))?,
            envelope_json: row.get(3).map_err(|error| db_error(port, error))?,
        })
    }
}

/// The break `row` shows, if any, checked in order: a gap before it, a link to the wrong
/// predecessor, then content that no longer hashes to the hash beside it.
fn chain_break(
    row: &ChainRow,
    expected: u64,
    previous: &ChainHash,
    port: PortName,
) -> Result<Option<ChainStatus>, PortError> {
    if row.seq != expected {
        // A gap. A record was removed from the middle of the log, so the counter and the
        // stored position no longer agree.
        return Ok(Some(ChainStatus::Broken {
            at_seq: expected,
            reason: ChainBreak::MissingRecord,
        }));
    }
    if row.prev_hash != previous.as_str() {
        return Ok(Some(ChainStatus::Broken {
            at_seq: row.seq,
            reason: ChainBreak::LinkMismatch,
        }));
    }

    // Recompute from the stored bytes. This is what catches an edit: the row still links to
    // its neighbour, but its content no longer hashes to the hash beside it.
    let stored: EventEnvelope<RawPayload> =
        serde_json::from_str(&row.envelope_json).map_err(|error| json_error(port, error))?;
    let link = ChainLink {
        seq: row.seq,
        prev_hash: ChainHash::from_hex(&row.prev_hash),
    };
    let recomputed = stored
        .chain_hash(&link, |bytes| Sha256::digest(bytes).into())
        .map_err(|error| json_error(port, error))?;
    if recomputed.as_str() != row.stored_hash {
        return Ok(Some(ChainStatus::Broken {
            at_seq: row.seq,
            reason: ChainBreak::ContentEdited,
        }));
    }
    Ok(None)
}

/// The statement reading one window of chained rows after a `seq`, in order.
fn window_statement(conn: &Connection) -> Result<rusqlite::Statement<'_>, PortError> {
    conn.prepare(
        "SELECT seq, prev_hash, hash, envelope FROM events
         WHERE store_id = ?1 AND seq > ?2
         ORDER BY seq
         LIMIT ?3",
    )
    .map_err(|error| db_error(PortName::EventStore, error))
}
