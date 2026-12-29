// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The request keys the store has used (ADR-0354): the port, and the SQL the writer thread runs for it.

use pos_ports::request_ledger::{
    RequestAnswer, RequestFingerprint, RequestKey, RequestLedger, RequestRecord, UsedKey,
};
use pos_ports::{PortError, PortName};
use pos_proto::ids::{DeviceId, EmployeeId, StoreId};
use pos_proto::time::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, params};
use tokio::sync::oneshot;

use crate::store::SqliteStore;
use crate::tx::SqliteTx;
use crate::writer::{Command, db_error};

const PORT: PortName = PortName::RequestLedger;

/// A key's row, buffered for the act's transaction.
#[derive(Debug)]
pub(crate) struct RequestWrite {
    store_id: StoreId,
    key: RequestKey,
    request: RequestRecord,
}

impl RequestWrite {
    /// Writes the row. A plain insert: a used key fails it, and the whole transaction with it.
    pub(crate) fn insert(&self, conn: &Connection) -> Result<(), PortError> {
        conn.execute(
            "INSERT INTO request_ledger
                 (store_id, request_key, fingerprint, device_id, employee_id, received_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                self.store_id.to_string(),
                self.key.as_str(),
                self.request.fingerprint.as_bytes(),
                self.request.device_id.to_string(),
                self.request.employee_id.map(|id| id.to_string()),
                self.request.received_at.as_milliseconds_since_epoch(),
            ],
        )
        .map(|_| ())
        .map_err(|error| {
            if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
                return PortError::already_exists(PORT, "this request key is used")
                    .with_source(error);
            }
            db_error(PORT, error)
        })
    }
}

/// What the writer thread is asked about the ledger outside a transaction.
pub(crate) enum RequestCommand {
    /// A key's row.
    LookUp {
        store_id: StoreId,
        key: RequestKey,
        reply: oneshot::Sender<Result<Option<UsedKey>, PortError>>,
    },
    /// Keep a used key's first answer.
    KeepAnswer {
        store_id: StoreId,
        key: RequestKey,
        answer: RequestAnswer,
        reply: oneshot::Sender<Result<bool, PortError>>,
    },
    /// Forget the oldest keys.
    Sweep {
        store_id: StoreId,
        before: Timestamp,
        limit: u32,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
}

impl RequestCommand {
    /// Runs it and replies.
    pub(crate) fn answer(self, conn: &Connection) {
        match self {
            Self::LookUp {
                store_id,
                key,
                reply,
            } => {
                let _ = reply.send(look_up(conn, store_id, &key));
            }
            Self::KeepAnswer {
                store_id,
                key,
                answer,
                reply,
            } => {
                let _ = reply.send(keep_answer(conn, store_id, &key, &answer));
            }
            Self::Sweep {
                store_id,
                before,
                limit,
                reply,
            } => {
                let _ = reply.send(sweep(conn, store_id, before, limit));
            }
        }
    }
}

fn look_up(
    conn: &Connection,
    store_id: StoreId,
    key: &RequestKey,
) -> Result<Option<UsedKey>, PortError> {
    conn.query_row(
        "SELECT fingerprint, device_id, employee_id, received_at_ms,
                answer_status, answer_reason, answer_content_type, answer_body
         FROM request_ledger WHERE store_id = ?1 AND request_key = ?2",
        params![store_id.to_string(), key.as_str()],
        |row| Ok(used_key(row)),
    )
    .optional()
    .map_err(|error| db_error(PORT, error))?
    .transpose()
}

fn used_key(row: &Row<'_>) -> Result<UsedKey, PortError> {
    let column = |error| db_error(PORT, error);
    let device_id: String = row.get(1).map_err(column)?;
    let employee_id: Option<String> = row.get(2).map_err(column)?;
    let status: Option<u16> = row.get(4).map_err(column)?;
    let answer = match status {
        Some(status) => Some(RequestAnswer {
            status,
            reason: row.get(5).map_err(column)?,
            content_type: row.get(6).map_err(column)?,
            body: row.get(7).map_err(column)?,
        }),
        None => None,
    };
    Ok(UsedKey {
        request: RequestRecord {
            fingerprint: RequestFingerprint::from_bytes(row.get(0).map_err(column)?),
            device_id: device_id.parse::<DeviceId>().map_err(unreadable)?,
            employee_id: employee_id
                .map(|id| id.parse::<EmployeeId>())
                .transpose()
                .map_err(unreadable)?,
            received_at: Timestamp::from_milliseconds_since_epoch(row.get(3).map_err(column)?)
                .map_err(unreadable)?,
        },
        answer,
    })
}

fn unreadable(error: impl core::error::Error + Send + Sync + 'static) -> PortError {
    PortError::internal(PORT, "a stored request key could not be read").with_source(error)
}

fn keep_answer(
    conn: &Connection,
    store_id: StoreId,
    key: &RequestKey,
    answer: &RequestAnswer,
) -> Result<bool, PortError> {
    conn.execute(
        "UPDATE request_ledger SET answer_status = ?3, answer_reason = ?4,
             answer_content_type = ?5, answer_body = ?6
         WHERE store_id = ?1 AND request_key = ?2 AND answer_status IS NULL",
        params![
            store_id.to_string(),
            key.as_str(),
            answer.status,
            answer.reason,
            answer.content_type,
            answer.body,
        ],
    )
    .map(|changed| changed > 0)
    .map_err(|error| db_error(PORT, error))
}

fn sweep(
    conn: &Connection,
    store_id: StoreId,
    before: Timestamp,
    limit: u32,
) -> Result<u64, PortError> {
    conn.execute(
        "DELETE FROM request_ledger WHERE store_id = ?1 AND request_key IN (
             SELECT request_key FROM request_ledger
             WHERE store_id = ?1 AND received_at_ms < ?2
             ORDER BY received_at_ms LIMIT ?3)",
        params![
            store_id.to_string(),
            before.as_milliseconds_since_epoch(),
            limit
        ],
    )
    .map(|gone| u64::try_from(gone).unwrap_or(u64::MAX))
    .map_err(|error| db_error(PORT, error))
}

impl RequestLedger for SqliteStore {
    async fn use_key(
        &self,
        tx: &mut SqliteTx,
        store_id: StoreId,
        key: &RequestKey,
        request: &RequestRecord,
    ) -> Result<(), PortError> {
        tx.writes.request = Some(RequestWrite {
            store_id,
            key: key.clone(),
            request: request.clone(),
        });
        Ok(())
    }

    async fn used_key(
        &self,
        store_id: StoreId,
        key: &RequestKey,
    ) -> Result<Option<UsedKey>, PortError> {
        let key = key.clone();
        self.ask(PORT, move |reply| {
            Command::Requests(RequestCommand::LookUp {
                store_id,
                key,
                reply,
            })
        })
        .await
    }

    async fn keep_answer(
        &self,
        store_id: StoreId,
        key: &RequestKey,
        answer: &RequestAnswer,
    ) -> Result<bool, PortError> {
        let (key, answer) = (key.clone(), answer.clone());
        self.ask(PORT, move |reply| {
            Command::Requests(RequestCommand::KeepAnswer {
                store_id,
                key,
                answer,
                reply,
            })
        })
        .await
    }

    async fn forget_keys(
        &self,
        store_id: StoreId,
        before: Timestamp,
        limit: u32,
    ) -> Result<u64, PortError> {
        self.ask(PORT, move |reply| {
            Command::Requests(RequestCommand::Sweep {
                store_id,
                before,
                limit,
                reply,
            })
        })
        .await
    }
}
