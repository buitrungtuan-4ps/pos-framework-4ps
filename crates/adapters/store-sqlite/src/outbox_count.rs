// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Counting the outbox: every waiting event, or those of one type
//! ([ADR-0264](../../../../docs/adr/0264-the-outbox-counts-the-bills-waiting-to-be-sent.md)).
//!
//! The count of one type is what the till's "N hóa đơn chờ gửi" reads. It is a range of the
//! `outbox_event_type` index that migration 0017 adds and fills, never a parse of the envelopes,
//! so it stays cheap at any depth (ADR-0137).

use rusqlite::{Connection, params};

use pos_ports::{PortError, PortName};
use pos_proto::events::EventType;
use pos_proto::ids::StoreId;

use crate::store::SqliteStore;
use crate::writer::{Command, db_error};

impl SqliteStore {
    /// How many events wait in `store_id`'s outbox, of `event_type` where one is named.
    pub(crate) async fn count_outbox(
        &self,
        store_id: StoreId,
        event_type: Option<EventType>,
    ) -> Result<u64, PortError> {
        self.ask(PortName::EventStore, move |reply| Command::OutboxDepth {
            store_id,
            event_type,
            reply,
        })
        .await
    }
}

/// The count itself, on the writer's connection.
pub(crate) fn depth(
    conn: &Connection,
    store_id: StoreId,
    event_type: Option<EventType>,
) -> Result<u64, PortError> {
    let port = PortName::EventStore;
    let depth: i64 = match event_type {
        Some(event_type) => conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE store_id = ?1 AND event_type = ?2",
            params![store_id.to_string(), event_type.as_str()],
            |row| row.get(0),
        ),
        None => conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE store_id = ?1",
            params![store_id.to_string()],
            |row| row.get(0),
        ),
    }
    .map_err(|error| db_error(port, error))?;
    Ok(u64::try_from(depth).unwrap_or(u64::MAX))
}
