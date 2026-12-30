// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The log by business day, for the comparison with the cloud's
//! ([ADR-0381](../../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)): a total
//! per day kept with every commit, and the events a day still holds.
//!
//! Inherent rather than on `EventStore`, for the reason `verify_chain` is: one loop of the edge asks it.

use pos_ports::{PortError, PortName};
use pos_proto::chain::ChainHash;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{EventId, StoreId};
use pos_proto::time::BusinessDate;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use tokio::sync::oneshot;

use crate::store::SqliteStore;
use crate::writer::{Command, db_error, json_error};

const PORT: PortName = PortName::EventStore;

/// How many log positions one read of a day looks through. The envelopes are parsed on the writer thread,
/// which every sale waits on, so it is about the cost of one ordinary write.
const DAY_CHUNK: i64 = 1_000;

/// What the store committed for one business day, whether or not it still holds the events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayTotal {
    /// The day.
    pub business_date: BusinessDate,
    /// How many events.
    pub events: u64,
    /// The last of them.
    pub last_event_id: EventId,
    /// Its chain hash.
    pub last_hash: ChainHash,
}

/// Some of the events a day still holds, and where to go on from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayEvents {
    /// Their ids, in commit order.
    pub event_ids: Vec<EventId>,
    /// The position to read after next, or `None` when the day has no more.
    pub next: Option<u64>,
}

type Reply<T> = oneshot::Sender<Result<T, PortError>>;

/// What the writer thread is asked about the log's days.
pub(crate) enum DayCommand {
    /// The newest `limit` days before `before`, or `None` while an event waits in the outbox.
    Totals {
        store_id: StoreId,
        before: BusinessDate,
        limit: u32,
        reply: Reply<Option<Vec<DayTotal>>>,
    },
    /// The day's events in the next [`DAY_CHUNK`] positions after `after`.
    Events {
        store_id: StoreId,
        business_date: BusinessDate,
        after: u64,
        reply: Reply<DayEvents>,
    },
    /// The events of these ids the store still holds.
    Envelopes {
        store_id: StoreId,
        event_ids: Vec<EventId>,
        reply: Reply<Vec<EventEnvelope<RawPayload>>>,
    },
}

impl DayCommand {
    pub(crate) fn answer(self, conn: &Connection) {
        match self {
            Self::Totals {
                store_id,
                before,
                limit,
                reply,
            } => {
                let _ = reply.send(totals(conn, store_id, before, limit));
            }
            Self::Events {
                store_id,
                business_date,
                after,
                reply,
            } => {
                let _ = reply.send(day_events(conn, store_id, business_date, after));
            }
            Self::Envelopes {
                store_id,
                event_ids,
                reply,
            } => {
                let _ = reply.send(envelopes(conn, store_id, &event_ids));
            }
        }
    }
}

impl SqliteStore {
    /// What the store committed for each of its newest `limit` business days before `before`, newest first.
    /// `None` while an event waits in the outbox: the cloud would lack it for no fault of its own.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached.
    pub async fn day_totals(
        &self,
        store_id: StoreId,
        before: BusinessDate,
        limit: u32,
    ) -> Result<Option<Vec<DayTotal>>, PortError> {
        self.ask(PORT, move |reply| {
            Command::Days(DayCommand::Totals {
                store_id,
                before,
                limit,
                reply,
            })
        })
        .await
    }

    /// The ids of the events a business day still holds after the position `after` (0 to begin), a bounded
    /// part of the log at a time. A part may hold none and not be the last.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached.
    pub async fn day_events(
        &self,
        store_id: StoreId,
        business_date: BusinessDate,
        after: u64,
    ) -> Result<DayEvents, PortError> {
        self.ask(PORT, move |reply| {
            Command::Days(DayCommand::Events {
                store_id,
                business_date,
                after,
                reply,
            })
        })
        .await
    }

    /// The events of `event_ids` the store still holds, as it committed them.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached.
    pub async fn events_by_id(
        &self,
        store_id: StoreId,
        event_ids: Vec<EventId>,
    ) -> Result<Vec<EventEnvelope<RawPayload>>, PortError> {
        self.ask(PORT, move |reply| {
            Command::Days(DayCommand::Envelopes {
                store_id,
                event_ids,
                reply,
            })
        })
        .await
    }
}

/// Counts one committed event into its business day, in the event's own transaction.
pub(crate) fn count(
    conn: &Connection,
    event: &EventEnvelope<RawPayload>,
    seq: u64,
    hash: &ChainHash,
) -> Result<(), PortError> {
    let seq = i64::try_from(seq).unwrap_or(i64::MAX);
    conn.prepare_cached(
        "INSERT INTO event_days
             (store_id, business_date, events, first_seq, last_seq, last_event_id, last_hash)
         VALUES (?1, ?2, 1, ?3, ?3, ?4, ?5)
         ON CONFLICT (store_id, business_date) DO UPDATE SET
             events = events + 1,
             last_seq = excluded.last_seq,
             last_event_id = excluded.last_event_id,
             last_hash = excluded.last_hash",
    )
    .and_then(|mut statement| {
        statement.execute(params![
            event.store_id.to_string(),
            event.business_date.to_string(),
            seq,
            event.event_id.to_string(),
            hash.as_str(),
        ])
    })
    .map(|_| ())
    .map_err(|error| db_error(PORT, error))
}

fn unreadable(what: &'static str) -> PortError {
    PortError::internal(PORT, what)
}

fn totals(
    conn: &Connection,
    store_id: StoreId,
    before: BusinessDate,
    limit: u32,
) -> Result<Option<Vec<DayTotal>>, PortError> {
    let failed = |error| db_error(PORT, error);
    let store = store_id.to_string();
    let waiting: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM outbox WHERE store_id = ?1)",
            params![store],
            |row| row.get(0),
        )
        .map_err(failed)?;
    if waiting {
        return Ok(None);
    }
    let mut statement = conn
        .prepare(
            "SELECT business_date, events, last_event_id, last_hash FROM event_days
             WHERE store_id = ?1 AND business_date < ?2
             ORDER BY business_date DESC LIMIT ?3",
        )
        .map_err(failed)?;
    let read = |row: &Row<'_>| -> rusqlite::Result<(String, i64, String, String)> {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    };
    let rows = statement
        .query_map(params![store, before.to_string(), i64::from(limit)], read)
        .map_err(failed)?;
    let mut days = Vec::new();
    for row in rows {
        let (date, events, last_event_id, last_hash) = row.map_err(failed)?;
        days.push(DayTotal {
            business_date: date
                .parse()
                .map_err(|_| unreadable("a stored business date is not a date"))?,
            events: u64::try_from(events).unwrap_or(0),
            last_event_id: last_event_id
                .parse()
                .map_err(|_| unreadable("a stored event id is not a ULID"))?,
            last_hash: ChainHash::from_hex(&last_hash),
        });
    }
    Ok(Some(days))
}

fn day_events(
    conn: &Connection,
    store_id: StoreId,
    business_date: BusinessDate,
    after: u64,
) -> Result<DayEvents, PortError> {
    let failed = |error| db_error(PORT, error);
    let (store, date) = (store_id.to_string(), business_date.to_string());
    // The part of the day still in the log: retention deletes from the oldest on.
    let span: Option<(i64, i64)> = conn
        .query_row(
            "SELECT max(day.first_seq, (SELECT min(seq) FROM events WHERE store_id = ?1)), day.last_seq
             FROM event_days AS day WHERE day.store_id = ?1 AND day.business_date = ?2",
            params![store, date],
            |row| Ok((row.get::<_, Option<i64>>(0)?.unwrap_or(i64::MAX), row.get(1)?)),
        )
        .optional()
        .map_err(failed)?;
    let (first, last) = span.unwrap_or((i64::MAX, 0));
    let from = i64::try_from(after)
        .unwrap_or(i64::MAX)
        .max(first.saturating_sub(1));
    let through = from.saturating_add(DAY_CHUNK).min(last);
    let mut statement = conn
        .prepare_cached(
            "SELECT event_id FROM events
             WHERE store_id = ?1 AND seq > ?2 AND seq <= ?3
               AND json_extract(envelope, '$.business_date') = ?4
             ORDER BY seq",
        )
        .map_err(failed)?;
    let rows = statement
        .query_map(params![store, from, through, date], |row| {
            row.get::<_, String>(0)
        })
        .map_err(failed)?;
    let mut event_ids = Vec::new();
    for row in rows {
        let id = row.map_err(failed)?;
        event_ids.push(
            id.parse()
                .map_err(|_| unreadable("a stored event id is not a ULID"))?,
        );
    }
    Ok(DayEvents {
        event_ids,
        next: (through < last)
            .then(|| u64::try_from(through).ok())
            .flatten(),
    })
}

fn envelopes(
    conn: &Connection,
    store_id: StoreId,
    event_ids: &[EventId],
) -> Result<Vec<EventEnvelope<RawPayload>>, PortError> {
    let store = store_id.to_string();
    let mut statement = conn
        .prepare_cached("SELECT envelope FROM events WHERE store_id = ?1 AND event_id = ?2")
        .map_err(|error| db_error(PORT, error))?;
    let mut events = Vec::with_capacity(event_ids.len());
    for event_id in event_ids {
        let json: Option<String> = statement
            .query_row(params![store, event_id.to_string()], |row| row.get(0))
            .optional()
            .map_err(|error| db_error(PORT, error))?;
        if let Some(json) = json {
            events.push(serde_json::from_str(&json).map_err(|error| json_error(PORT, error))?);
        }
    }
    Ok(events)
}
