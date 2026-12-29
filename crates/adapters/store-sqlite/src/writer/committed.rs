// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Reading the log in the order it was committed (ADR-0349 decision 9).

use core::num::NonZeroU32;

use pos_ports::event_store::{CommittedEvent, LogPosition};
use pos_ports::{PortError, PortName};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::StoreId;
use rusqlite::{Connection, params};
use tokio::sync::oneshot;

use super::{db_error, json_error};

/// A page asked of the writer thread.
pub(crate) struct ReadCommitted {
    pub(crate) store_id: StoreId,
    pub(crate) after: Option<LogPosition>,
    pub(crate) limit: NonZeroU32,
    pub(crate) reply: oneshot::Sender<Result<Vec<CommittedEvent>, PortError>>,
}

impl ReadCommitted {
    /// Reads the page and sends it back.
    pub(super) fn answer(self, conn: &Connection) {
        let page = read_committed(conn, self.store_id, self.after, self.limit);
        let _ = self.reply.send(page);
    }
}

/// The log in commit order, which is `seq`: one event holds one, so the id never decides (ADR-0351
/// decision 7).
fn read_committed(
    conn: &Connection,
    store_id: StoreId,
    after: Option<LogPosition>,
    limit: NonZeroU32,
) -> Result<Vec<CommittedEvent>, PortError> {
    let port = PortName::EventStore;
    let after = after.map_or(0, |after| i64::try_from(after.position).unwrap_or(i64::MAX));
    let mut statement = conn
        .prepare_cached(
            "SELECT seq, envelope FROM events
             WHERE store_id = ?1 AND seq > ?2
             ORDER BY seq LIMIT ?3",
        )
        .map_err(|error| db_error(port, error))?;
    let rows = statement
        .query_map(
            params![store_id.to_string(), after, i64::from(limit.get())],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .map_err(|error| db_error(port, error))?;
    let mut events = Vec::new();
    for row in rows {
        let (seq, json) = row.map_err(|error| db_error(port, error))?;
        let envelope: EventEnvelope<RawPayload> =
            serde_json::from_str(&json).map_err(|error| json_error(port, error))?;
        events.push(CommittedEvent {
            position: LogPosition {
                position: u64::try_from(seq).unwrap_or(0),
                event_id: envelope.event_id,
            },
            envelope,
        });
    }
    Ok(events)
}
