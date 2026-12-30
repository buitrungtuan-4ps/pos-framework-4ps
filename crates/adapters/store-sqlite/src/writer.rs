// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The single writer thread (ADR-0015).
//!
//! One OS thread owns the one `Connection`. Every operation — read and write — arrives as a
//! [`Command`] carrying a `oneshot` reply, so the async port methods stay `async fn` while the
//! blocking SQLite calls happen here, off the executor. Serialising through one thread is the whole
//! write-concurrency story: no `SQLITE_BUSY`, and the outbox position is a monotone rowid assigned
//! inside the commit transaction.

use core::num::NonZeroU32;
use device_registry::run_registry;
pub(crate) use device_registry::{DeviceSessionRow, PairedDeviceRow, RegistryCommand};
use events::{
    acknowledge, contains, outbox_batch, read, read_chain_anchor, read_chain_checkpoint,
    write_events,
};
use numbers::{allocate_queue_number, allocate_receipt, queue_number_for, raise_receipt_floor};
pub use print_jobs::{
    ClaimedPrintJob, PrintAgentBacklog, PrintAgentClaim, PrintAgentStanding, PrintEnqueue,
    QueuedPrintJob,
};
use print_jobs::{
    acknowledge_print_job, claim_print_agent, claim_print_jobs, enqueue_print_job,
    expire_print_jobs, print_agent_backlogs, print_agent_for_device, print_agent_standing,
    revoke_print_agent, touch_print_agent,
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tokio::sync::{mpsc, oneshot};

use pos_ports::config_store::{ConfigSnapshot, ConfigUpdate};
use pos_ports::event_store::{ChainAnchor, OutboxPosition, OutboxRecord};
use pos_ports::subject_store::REDACTION;
use pos_ports::{PortError, PortName};
use pos_proto::chain::{ChainHash, ChainStatus};
use pos_proto::einvoice::InvoiceSymbol;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{BillId, EventId, OrderId, StoreId};
use pos_proto::time::{BusinessDate, Timestamp};

use crate::event_days::DayCommand;
use crate::request_ledger::RequestCommand;
use crate::tx::Writes;
use chain_walk::verify_chain_chunk;
pub(crate) use committed::ReadCommitted;
pub(crate) use retention::PruneChunk;
use retention::prune_events;

mod chain_walk;
mod committed;
mod device_registry;
mod events;
mod invoice_counters;
mod numbers;
mod print_jobs;
mod retention;

/// An inbound-order idempotency row buffered for the order's transaction (ADR-0064). The record is
/// pre-serialised to JSON by the store so the writer thread stays free of `pos_ports` types.
#[derive(Debug)]
pub(crate) struct IntakeWrite {
    pub(crate) store_id: StoreId,
    pub(crate) sales_channel: String,
    pub(crate) external_reference: String,
    pub(crate) record_json: String,
}

/// A subject row buffered for the settle's transaction
/// ([ADR-0107](../../../../docs/adr/0107-the-buyer-is-a-subject.md)). The fields arrive pre-serialised
/// to JSON by the store, so the writer thread stays free of `pos_ports` types — and so this file
/// never has to know that the JSON it is moving is somebody's name.
#[derive(Debug)]
pub(crate) struct SubjectWrite {
    pub(crate) store_id: StoreId,
    pub(crate) subject_id: String,
    pub(crate) collected_at_ms: i64,
    pub(crate) fields_json: String,
    pub(crate) masked_at_ms: Option<i64>,
    /// The record's own expiry (ADR-0206 decision 1), or `None` for the store's default retention.
    pub(crate) retain_until_ms: Option<i64>,
}

/// A unit of work for the writer thread. Every variant carries the channel its result returns on.
pub(crate) enum Command {
    /// Flush what a transaction buffered in one SQLite transaction.
    Commit {
        writes: Box<Writes>,
        reply: oneshot::Sender<Result<(), PortError>>,
    },
    /// Read a store's chain head, for the anchor (ADR-0131).
    ChainHead {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Option<ChainAnchor>, PortError>>,
    },
    /// Walk up to `limit` records of a store's chain from `cursor` (ADR-0131 decision 3).
    ///
    /// One chunk, not the whole log: this runs on the single writer thread, so a walk that took
    /// the thread for its full length would stall every sale behind it for as long as the store
    /// has been trading. The caller loops until the reply says `Finished`.
    VerifyChainChunk {
        store_id: StoreId,
        cursor: ChainCursor,
        limit: u32,
        reply: oneshot::Sender<Result<ChainChunk, PortError>>,
    },
    /// Where the kept log begins: the `seq` and `hash` of the last record retention deleted
    /// (ADR-0145), or `None` when it has deleted nothing.
    ChainCheckpoint {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Option<(u64, ChainHash)>, PortError>>,
    },
    /// Delete up to `limit` of a store's events that are synced, older than `before`, and not the
    /// chain head, as a prefix in commit order (ADR-0145). One chunk, for the reason
    /// `VerifyChainChunk` is one: this runs on the writer thread every sale waits on.
    PruneEvents {
        store_id: StoreId,
        before: Timestamp,
        limit: u32,
        reply: oneshot::Sender<Result<PruneChunk, PortError>>,
    },
    /// Read a store's events, ascending by `event_id`, after an optional cursor.
    Read {
        store_id: StoreId,
        after: Option<EventId>,
        limit: NonZeroU32,
        reply: oneshot::Sender<Result<Vec<EventEnvelope<RawPayload>>, PortError>>,
    },
    /// Read a store's events in commit order, after an optional position.
    ReadCommitted(ReadCommitted),
    /// Ask about the request keys used (ADR-0354).
    Requests(RequestCommand),
    /// Ask about the log's business days (ADR-0381).
    Days(DayCommand),
    /// Whether a store already holds an event.
    Contains {
        store_id: StoreId,
        event_id: EventId,
        reply: oneshot::Sender<Result<bool, PortError>>,
    },
    /// A page of the outbox in commit order, after a position.
    OutboxBatch {
        store_id: StoreId,
        after: OutboxPosition,
        limit: NonZeroU32,
        reply: oneshot::Sender<Result<Vec<OutboxRecord>, PortError>>,
    },
    /// Remove every outbox record through a position; returns how many went.
    Acknowledge {
        store_id: StoreId,
        through: OutboxPosition,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// How many undelivered events a store has.
    OutboxDepth {
        store_id: StoreId,
        /// Only events of this type, where one is named (ADR-0264).
        event_type: Option<pos_proto::events::EventType>,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// The config version a store currently runs.
    Current {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Option<ConfigSnapshot>, PortError>>,
    },
    /// The last config version that applied cleanly.
    LastKnownGood {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Option<ConfigSnapshot>, PortError>>,
    },
    /// Allocate (or return the already-allocated) gapless receipt number for a bill.
    AllocateReceipt {
        store_id: StoreId,
        bill_id: BillId,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// Each symbol's last e-invoice number that retention kept (ADR-0347).
    InvoiceCounters {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Vec<(InvoiceSymbol, u32)>, PortError>>,
    },
    /// Raise the receipt counter so the next number is above `floor` (ADR-0149).
    RaiseReceiptFloor {
        store_id: StoreId,
        floor: u64,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// Allocate (or return the already-allocated) daily queue number for a tableless order.
    AllocateQueueNumber {
        store_id: StoreId,
        business_date: BusinessDate,
        order_id: OrderId,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// The queue number an order was already given, or `None`. A **read**: unlike
    /// [`Command::AllocateQueueNumber`] it never mints one, so a screen can show the number the
    /// counter shouted without a GET minting numbers for orders that have none.
    QueueNumberFor {
        store_id: StoreId,
        order_id: OrderId,
        reply: oneshot::Sender<Result<Option<u64>, PortError>>,
    },
    /// The intake-ledger record a `(store, sales_channel, external_reference)` already produced, as
    /// stored JSON, or `None`.
    LookUpIntake {
        store_id: StoreId,
        sales_channel: String,
        external_reference: String,
        reply: oneshot::Sender<Result<Option<String>, PortError>>,
    },
    /// Record the store's latest OTA self-test, replacing any earlier one.
    RecordSelfTest {
        store_id: StoreId,
        row: SelfTestRow,
        reply: oneshot::Sender<Result<(), PortError>>,
    },
    /// The store's last OTA self-test, or `None` if it has never recorded one.
    LastSelfTest {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Option<SelfTestRow>, PortError>>,
    },
    /// Take the store's lease generation if it holds none yet, and report the one it holds either
    /// way (ADR-0108). **Take-once**: an existing row is never overwritten, so a
    /// superseded box cannot re-promote itself by adopting the newer generation it just read.
    TakeLease {
        store_id: StoreId,
        generation: i64,
        reply: oneshot::Sender<Result<i64, PortError>>,
    },
    /// The lease generation the store holds, or `None` if it has never taken one.
    /// Forgets the lease generation this store holds, so the next take is a first sight again
    /// ([ADR-0123](../../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)).
    ForgetLease {
        store_id: StoreId,
        reply: oneshot::Sender<Result<(), PortError>>,
    },
    HeldLease {
        store_id: StoreId,
        reply: oneshot::Sender<Result<Option<i64>, PortError>>,
    },
    /// One subject's stored row (ADR-0107), or `None`. Deliberately by id: there is no
    /// read-them-all, because a query that could enumerate personal data is a query that can export
    /// it.
    FetchSubject {
        store_id: StoreId,
        subject_id: String,
        reply: oneshot::Sender<Result<Option<SubjectWrite>, PortError>>,
    },
    /// The retention sweep: scrub every unmasked subject past its own expiry, or without one
    /// collected at or before a cutoff, returning how many rows changed (ADR-0107, ADR-0035,
    /// ADR-0206).
    MaskSubjects {
        store_id: StoreId,
        cutoff_ms: i64,
        now_ms: i64,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// Puts a rendered job on an agent's queue, unless the printer is at its cap (ADR-0112).
    EnqueuePrintJob {
        job: QueuedPrintJob,
        queued_at_ms: i64,
        expires_at_ms: i64,
        cap: u32,
        reply: oneshot::Sender<Result<PrintEnqueue, PortError>>,
    },
    /// Leases the oldest unexpired, unclaimed job for each printer this agent owns (ADR-0112).
    ClaimPrintJobs {
        agent_device_id: String,
        now_ms: i64,
        claim_expires_at_ms: i64,
        reply: oneshot::Sender<Result<Vec<ClaimedPrintJob>, PortError>>,
    },
    /// Deletes an acknowledged job, reporting whether it was still there (ADR-0112).
    AcknowledgePrintJob {
        job_id: String,
        agent_device_id: String,
        reply: oneshot::Sender<Result<bool, PortError>>,
    },
    /// Deletes every job past its TTL, reporting how many (ADR-0112).
    ClaimPrintAgent {
        agent_device_id: String,
        paired_device_id: String,
        now_ms: i64,
        reply: oneshot::Sender<Result<PrintAgentClaim, PortError>>,
    },
    RevokePrintAgent {
        agent_device_id: String,
        paired_device_id: String,
        reply: oneshot::Sender<Result<bool, PortError>>,
    },
    /// Records that a bound agent asked for work, without ever creating a binding (ADR-0112).
    TouchPrintAgent {
        agent_device_id: String,
        paired_device_id: String,
        now_ms: i64,
        reply: oneshot::Sender<Result<bool, PortError>>,
    },
    PrintAgentForDevice {
        paired_device_id: String,
        reply: oneshot::Sender<Result<Option<String>, PortError>>,
    },
    PrintAgentStandingFor {
        agent_device_id: String,
        reply: oneshot::Sender<Result<Option<PrintAgentStanding>, PortError>>,
    },
    /// Every binding with the age of its oldest unacknowledged job, for the heartbeat (ADR-0112).
    PrintAgentBacklogs {
        now_ms: i64,
        reply: oneshot::Sender<Result<Vec<PrintAgentBacklog>, PortError>>,
    },
    ExpirePrintJobs {
        now_ms: i64,
        reply: oneshot::Sender<Result<u64, PortError>>,
    },
    /// Anything in the device registry (ADR-0091), grouped because it is a distinct concern from
    /// the event store and keeps this enum's dispatch readable.
    Registry(RegistryCommand),
}

/// The store's last self-test as it sits in `ota_self_test`: the release that was
/// tested and whether it passed. The version travels as its wire string, so this row stays a plain
/// data carrier and `pos-edge` owns the parse back into a `ReleaseVersion`.
#[derive(Debug, Clone)]
pub(crate) struct SelfTestRow {
    pub(crate) version: String,
    pub(crate) passed: bool,
}

/// The writer loop: drain commands until every sender is gone, then close the connection.
///
/// A `send` that fails means the caller's future was dropped before its reply arrived — the caller
/// no longer cares, so the reply is discarded.
#[expect(
    clippy::too_many_lines,
    reason = "a dispatch table: one arm per command, each forwarding to its own function. Its \
              length is the number of commands, and splitting it would scatter the \
              command-to-handler mapping this loop exists to make obvious in one place."
)]
pub(crate) fn run(mut conn: Connection, mut rx: mpsc::Receiver<Command>) {
    while let Some(command) = rx.blocking_recv() {
        match command {
            Command::Commit { writes, reply } => {
                let _ = reply.send(commit(&mut conn, *writes));
            }
            Command::FetchSubject {
                store_id,
                subject_id,
                reply,
            } => {
                let _ = reply.send(fetch_subject(&conn, store_id, &subject_id));
            }
            Command::MaskSubjects {
                store_id,
                cutoff_ms,
                now_ms,
                reply,
            } => {
                let _ = reply.send(mask_subjects(&conn, store_id, cutoff_ms, now_ms));
            }
            Command::ChainHead { store_id, reply } => {
                let _ = reply.send(read_chain_anchor(&conn, store_id));
            }
            Command::VerifyChainChunk {
                store_id,
                cursor,
                limit,
                reply,
            } => {
                let _ = reply.send(verify_chain_chunk(&conn, store_id, &cursor, limit));
            }
            Command::ChainCheckpoint { store_id, reply } => {
                let _ = reply.send(read_chain_checkpoint(&conn, store_id));
            }
            Command::PruneEvents {
                store_id,
                before,
                limit,
                reply,
            } => {
                let _ = reply.send(prune_events(&mut conn, store_id, before, limit));
            }
            Command::Read {
                store_id,
                after,
                limit,
                reply,
            } => {
                let _ = reply.send(read(&conn, store_id, after, limit));
            }
            Command::ReadCommitted(asked) => asked.answer(&conn),
            Command::Contains {
                store_id,
                event_id,
                reply,
            } => {
                let _ = reply.send(contains(&conn, store_id, event_id));
            }
            Command::OutboxBatch {
                store_id,
                after,
                limit,
                reply,
            } => {
                let _ = reply.send(outbox_batch(&conn, store_id, after, limit));
            }
            Command::Acknowledge {
                store_id,
                through,
                reply,
            } => {
                let _ = reply.send(acknowledge(&conn, store_id, through));
            }
            Command::OutboxDepth {
                store_id,
                event_type,
                reply,
            } => {
                let _ = reply.send(crate::outbox_count::depth(&conn, store_id, event_type));
            }
            Command::Current { store_id, reply } => {
                let _ = reply.send(snapshot(&conn, "config_current", store_id));
            }
            Command::LastKnownGood { store_id, reply } => {
                let _ = reply.send(snapshot(&conn, "config_last_known_good", store_id));
            }
            Command::AllocateReceipt {
                store_id,
                bill_id,
                reply,
            } => {
                let _ = reply.send(allocate_receipt(&mut conn, store_id, bill_id));
            }
            Command::InvoiceCounters { store_id, reply } => {
                let _ = reply.send(invoice_counters::read_counters(&conn, store_id));
            }
            Command::RaiseReceiptFloor {
                store_id,
                floor,
                reply,
            } => {
                let _ = reply.send(raise_receipt_floor(&conn, store_id, floor));
            }
            Command::AllocateQueueNumber {
                store_id,
                business_date,
                order_id,
                reply,
            } => {
                let _ = reply.send(allocate_queue_number(
                    &mut conn,
                    store_id,
                    business_date,
                    order_id,
                ));
            }
            Command::QueueNumberFor {
                store_id,
                order_id,
                reply,
            } => {
                let _ = reply.send(queue_number_for(&conn, store_id, order_id));
            }
            Command::RecordSelfTest {
                store_id,
                row,
                reply,
            } => {
                let _ = reply.send(record_self_test(&conn, store_id, &row));
            }
            Command::LastSelfTest { store_id, reply } => {
                let _ = reply.send(last_self_test(&conn, store_id));
            }
            Command::TakeLease {
                store_id,
                generation,
                reply,
            } => {
                let _ = reply.send(take_lease(&conn, store_id, generation));
            }
            Command::EnqueuePrintJob {
                job,
                queued_at_ms,
                expires_at_ms,
                cap,
                reply,
            } => {
                let _ = reply.send(enqueue_print_job(
                    &conn,
                    &job,
                    queued_at_ms,
                    expires_at_ms,
                    cap,
                ));
            }
            Command::ClaimPrintJobs {
                agent_device_id,
                now_ms,
                claim_expires_at_ms,
                reply,
            } => {
                let _ = reply.send(claim_print_jobs(
                    &conn,
                    &agent_device_id,
                    now_ms,
                    claim_expires_at_ms,
                ));
            }
            Command::AcknowledgePrintJob {
                job_id,
                agent_device_id,
                reply,
            } => {
                let _ = reply.send(acknowledge_print_job(&conn, &job_id, &agent_device_id));
            }
            Command::ExpirePrintJobs { now_ms, reply } => {
                let _ = reply.send(expire_print_jobs(&conn, now_ms));
            }
            Command::ClaimPrintAgent {
                agent_device_id,
                paired_device_id,
                now_ms,
                reply,
            } => {
                let _ = reply.send(claim_print_agent(
                    &conn,
                    &agent_device_id,
                    &paired_device_id,
                    now_ms,
                ));
            }
            Command::RevokePrintAgent {
                agent_device_id,
                paired_device_id,
                reply,
            } => {
                let _ = reply.send(revoke_print_agent(
                    &conn,
                    &agent_device_id,
                    &paired_device_id,
                ));
            }
            Command::TouchPrintAgent {
                agent_device_id,
                paired_device_id,
                now_ms,
                reply,
            } => {
                let _ = reply.send(touch_print_agent(
                    &conn,
                    &agent_device_id,
                    &paired_device_id,
                    now_ms,
                ));
            }
            Command::PrintAgentForDevice {
                paired_device_id,
                reply,
            } => {
                let _ = reply.send(print_agent_for_device(&conn, &paired_device_id));
            }
            Command::PrintAgentStandingFor {
                agent_device_id,
                reply,
            } => {
                let _ = reply.send(print_agent_standing(&conn, &agent_device_id));
            }
            Command::PrintAgentBacklogs { now_ms, reply } => {
                let _ = reply.send(print_agent_backlogs(&conn, now_ms));
            }
            Command::ForgetLease { store_id, reply } => {
                let _ = reply.send(forget_lease(&conn, store_id));
            }
            Command::HeldLease { store_id, reply } => {
                let _ = reply.send(held_lease(&conn, store_id));
            }
            Command::LookUpIntake {
                store_id,
                sales_channel,
                external_reference,
                reply,
            } => {
                let _ = reply.send(look_up_intake(
                    &conn,
                    store_id,
                    &sales_channel,
                    &external_reference,
                ));
            }
            Command::Registry(command) => run_registry(&mut conn, command),
            Command::Requests(command) => command.answer(&conn),
            Command::Days(command) => command.answer(&conn),
        }
    }
}

/// An unexpected SQLite failure, its detail kept on the (redacted) source rather than the message.
pub(crate) fn db_error(port: PortName, error: rusqlite::Error) -> PortError {
    PortError::internal(port, "sqlite operation failed").with_source(error)
}

/// A serialisation failure — an envelope or snapshot that would not round-trip.
pub(crate) fn json_error(port: PortName, error: serde_json::Error) -> PortError {
    PortError::internal(port, "could not (de)serialise a stored value").with_source(error)
}

/// How many records one [`Command::VerifyChainChunk`] walks before handing the writer thread back.
///
/// The walk is a read, but it is dispatched on the single writer thread
/// ([ADR-0015](../../../../docs/adr/0015-sqlite-access.md)), so whatever it does, every sale queued
/// behind it waits. Measured at ~22 µs a record in a release build, a thousand records is ~22 ms:
/// about the cost of one ordinary write, and the most a bill can be delayed by a verification
/// running beside it. A whole-log walk in one command would hold the thread for seconds — nearly
/// four at ninety days of trading, sixteen at a year — which is why the walk is chunked rather
/// than merely moved off the boot path.
pub(crate) const CHAIN_CHUNK: u32 = 1_000;

/// Where a chunked walk got to, so the next chunk resumes exactly where this one stopped.
///
/// The hash is the load-bearing field: a chunk boundary is mid-chain, so the next chunk must know
/// what the record it starts on is required to link to. Carrying it here is what makes splitting
/// the walk lossless — the chain is checked link by link across the whole log exactly as a single
/// pass would, with the thread handed back in between.
#[derive(Debug, Clone)]
pub(crate) struct ChainCursor {
    /// Walk resumes at the first chained record after this `seq`.
    after_seq: u64,
    /// What that record's `prev_hash` must equal.
    expect_prev: ChainHash,
    /// Records verified so far, across every chunk.
    checked: u64,
}

impl ChainCursor {
    /// The start of a store's chain: before the first record, expecting the genesis link.
    pub(crate) fn start() -> Self {
        Self {
            after_seq: 0,
            expect_prev: ChainHash::genesis(),
            checked: 0,
        }
    }

    /// The start of what retention kept: after the checkpoint's record, expecting its hash
    /// (ADR-0145). The first kept record must follow it with no gap and link to it, exactly as
    /// every other record links to the one before.
    pub(crate) const fn resume(after_seq: u64, expect_prev: ChainHash) -> Self {
        Self {
            after_seq,
            expect_prev,
            checked: 0,
        }
    }
}

/// What one chunk of a walk concluded.
#[derive(Debug, Clone)]
pub(crate) enum ChainChunk {
    /// This chunk verified and the log continues; resume from here.
    More(ChainCursor),
    /// The walk ended — the whole chain is intact, or it stopped at a break.
    Finished(ChainStatus),
}

fn commit(conn: &mut Connection, writes: Writes) -> Result<(), PortError> {
    let port = PortName::EventStore;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| db_error(port, error))?;

    write_events(&tx, &writes.events)?;
    if let Some(request) = &writes.request {
        request.insert(&tx)?;
    }

    if let Some(update) = writes.config {
        let snapshot = match update {
            ConfigUpdate::Snapshot(snapshot) => snapshot,
            // A delta's target document is its patch: merging is P7's decision, and inventing a
            // patch format here would make the edge disagree with the cloud. Mirrors the fake.
            ConfigUpdate::Delta(delta) => ConfigSnapshot {
                config_version_id: delta.to_config_version_id,
                store_id: delta.store_id,
                document: delta.patch,
            },
        };
        let store_id = snapshot.store_id.to_string();
        let json = serde_json::to_string(&snapshot)
            .map_err(|error| json_error(PortName::ConfigStore, error))?;
        for table in ["config_current", "config_last_known_good"] {
            let sql = format!(
                "INSERT INTO {table} (store_id, snapshot) VALUES (?1, ?2)
                 ON CONFLICT (store_id) DO UPDATE SET snapshot = excluded.snapshot"
            );
            tx.execute(&sql, params![store_id, json])
                .map_err(|error| db_error(PortName::ConfigStore, error))?;
        }
    }

    if let Some(intake) = writes.intake {
        // A PLAIN insert, not insert-or-ignore: a second order racing in on the same key must fail
        // and roll the whole transaction back (this one writer thread serialises the two), never
        // duplicate. The caller resolves the loss by looking the key up (ADR-0064). Returning here
        // drops `tx`, rolling back the events written above with it — atomic by construction.
        let result = tx.execute(
            "INSERT INTO intake_ledger (store_id, sales_channel, external_reference, record)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                intake.store_id.to_string(),
                intake.sales_channel,
                intake.external_reference,
                intake.record_json,
            ],
        );
        if let Err(error) = result {
            return Err(intake_conflict_or_db_error(error));
        }
    }

    for subject in &writes.subjects {
        // Upsert rather than a plain insert: ids are minted fresh per record, so this is not a merge
        // policy anyone relies on — it is the absence of a failure mode, because a retried write must
        // not be able to fail a transaction that is otherwise sound (ADR-0107).
        tx.execute(
            "INSERT INTO subjects (store_id, subject_id, collected_at, fields, masked_at, retain_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (store_id, subject_id) DO UPDATE SET
                 collected_at = excluded.collected_at,
                 fields       = excluded.fields,
                 masked_at    = excluded.masked_at,
                 retain_until = excluded.retain_until",
            params![
                subject.store_id.to_string(),
                subject.subject_id,
                subject.collected_at_ms,
                subject.fields_json,
                subject.masked_at_ms,
                subject.retain_until_ms,
            ],
        )
        .map_err(|error| db_error(PortName::SubjectStore, error))?;
    }

    tx.commit().map_err(|error| db_error(port, error))
}

/// One subject row, by id, scoped to the store that recorded it.
fn fetch_subject(
    conn: &Connection,
    store_id: StoreId,
    subject_id: &str,
) -> Result<Option<SubjectWrite>, PortError> {
    let port = PortName::SubjectStore;
    let mut statement = conn
        .prepare_cached(
            "SELECT collected_at, fields, masked_at, retain_until FROM subjects
             WHERE store_id = ?1 AND subject_id = ?2",
        )
        .map_err(|error| db_error(port, error))?;
    let mut rows = statement
        .query(params![store_id.to_string(), subject_id])
        .map_err(|error| db_error(port, error))?;
    let Some(row) = rows.next().map_err(|error| db_error(port, error))? else {
        return Ok(None);
    };
    Ok(Some(SubjectWrite {
        store_id,
        subject_id: subject_id.to_owned(),
        collected_at_ms: row.get(0).map_err(|error| db_error(port, error))?,
        fields_json: row.get(1).map_err(|error| db_error(port, error))?,
        masked_at_ms: row.get(2).map_err(|error| db_error(port, error))?,
        retain_until_ms: row.get(3).map_err(|error| db_error(port, error))?,
    }))
}

/// The retention sweep (ADR-0107, ADR-0035): replace every field *value* with the redaction
/// sentinel and stamp `masked_at`, for unmasked rows whose own `retain_until` is at or before now,
/// and unmasked rows without one collected at or before the cutoff (ADR-0206 decision 1).
///
/// `json_group_object` rebuilds the document from its own keys, so the field names survive and the
/// values do not — which is what keeps "what kind of data was held" knowable after the data is gone.
/// The `masked_at IS NULL` guard is what makes a second sweep report zero rather than re-stamping
/// yesterday's masking.
fn mask_subjects(
    conn: &Connection,
    store_id: StoreId,
    cutoff_ms: i64,
    now_ms: i64,
) -> Result<u64, PortError> {
    let port = PortName::SubjectStore;
    let changed = conn
        .execute(
            "UPDATE subjects SET
                 fields = (SELECT json_group_object(key, ?4) FROM json_each(subjects.fields)),
                 masked_at = ?3
             WHERE store_id = ?1 AND masked_at IS NULL
               AND (retain_until <= ?3 OR (retain_until IS NULL AND collected_at <= ?2))",
            params![store_id.to_string(), cutoff_ms, now_ms, REDACTION],
        )
        .map_err(|error| db_error(port, error))?;
    Ok(u64::try_from(changed).unwrap_or(0))
}

/// A failed intake insert is either the key already existing — the concurrent-duplicate case the
/// plain insert exists to catch, reported as [`PortError::already_exists`] so the caller re-resolves
/// with a look-up — or a genuine store fault.
fn intake_conflict_or_db_error(error: rusqlite::Error) -> PortError {
    let port = PortName::IntakeLedger;
    if let rusqlite::Error::SqliteFailure(failure, _) = &error
        && failure.code == rusqlite::ErrorCode::ConstraintViolation
    {
        return PortError::already_exists(port, "an order already exists for this reference")
            .with_source(error);
    }
    db_error(port, error)
}

/// Allocates the next daily queue number for a tableless order, or returns the one it already has
/// (ADR-0064, the edge `OrderIn` authority).
///
/// The counter is keyed by `(store, business_date)`, so a business date the counter has never seen
/// starts at 1 — the daily reset, with no midnight job. One `IMMEDIATE` transaction does the whole
/// read-modify-write, and every allocation funnels through this one writer thread, so two channels
/// delivering at once are handed distinct numbers. Idempotency is the `queue_allocations` row: an
/// order that already has a number gets it back without advancing the counter, so a retry after a
/// crash shouts the same number rather than burning a second one.
/// Records the store's latest self-test, replacing any earlier one.
///
/// An upsert rather than an append: the rollback rule reads only the most recent verdict, and the
/// fleet's history is the cloud's through `CloudSync::report` (ADR-0078). Reported under
/// [`PortName::CloudSync`] because that is the port this state exists to serve — the OTA path — and a
/// fault here must not surface under whichever port happens to sit near it in a metric label.
fn record_self_test(
    conn: &Connection,
    store_id: StoreId,
    row: &SelfTestRow,
) -> Result<(), PortError> {
    let port = PortName::CloudSync;
    conn.execute(
        "INSERT INTO ota_self_test (store_id, version, passed, recorded_time)
         VALUES (?1, ?2, ?3, datetime('now'))
         ON CONFLICT (store_id) DO UPDATE SET
             version = excluded.version,
             passed = excluded.passed,
             recorded_time = excluded.recorded_time",
        params![store_id.to_string(), row.version, i64::from(row.passed)],
    )
    .map_err(|error| db_error(port, error))?;
    Ok(())
}

/// The store's last self-test, or `None` if it has never recorded one — a box that has never
/// installed anything, which the rollback rule reads as "nothing to revert from".
fn last_self_test(conn: &Connection, store_id: StoreId) -> Result<Option<SelfTestRow>, PortError> {
    let port = PortName::CloudSync;
    conn.query_row(
        "SELECT version, passed FROM ota_self_test WHERE store_id = ?1",
        params![store_id.to_string()],
        |row| {
            Ok(SelfTestRow {
                version: row.get(0)?,
                passed: row.get::<_, i64>(1)? != 0,
            })
        },
    )
    .optional()
    .map_err(|error| db_error(port, error))
}

/// Takes the store's lease generation if it holds none, and returns the one it holds either way
/// ([ADR-0108](../../../../docs/adr/0108-the-lease-generation-is-authority.md)).
///
/// `ON CONFLICT DO NOTHING` is the whole mechanism, and it is deliberately not an upsert: a box that
/// already holds a generation keeps it, so the value that comes back from a superseded box is the
/// *old* one and `lease_standing` reads `Superseded`. Make this an `UPDATE` and a replaced machine
/// re-promotes itself on its next config pull.
///
/// The read that follows is in the same connection and this writer is single-threaded, so the insert
/// and the read-back cannot be interleaved by another writer — the returned value is exactly what the
/// store holds after the take.
///
/// Reported under [`PortName::CloudSync`], like the self-test beside it: this state exists to serve
/// the cloud-facing OTA path, and a fault here must not surface under whichever port happens to sit
/// near it in a metric label.
fn take_lease(conn: &Connection, store_id: StoreId, generation: i64) -> Result<i64, PortError> {
    let port = PortName::CloudSync;
    conn.execute(
        "INSERT INTO store_lease (store_id, generation, taken_time)
         VALUES (?1, ?2, datetime('now'))
         ON CONFLICT (store_id) DO NOTHING",
        params![store_id.to_string(), generation],
    )
    .map_err(|error| db_error(port, error))?;
    conn.query_row(
        "SELECT generation FROM store_lease WHERE store_id = ?1",
        params![store_id.to_string()],
        |row| row.get::<_, i64>(0),
    )
    .map_err(|error| db_error(port, error))
}

/// Deletes this store's held lease generation, so the next
/// [`take_lease`] is a first sight again
/// ([ADR-0123](../../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)).
///
/// # The one caller, and why the take-once rule survives it
///
/// Activation, and nothing else. Take-once exists so a *running* box cannot re-promote itself off a
/// config pull; it was never meant to bind a generation to a **disk**. But that is what it does, and
/// `docs/guides/bring-a-store-online.md` tells an operator replacing a dead machine to copy
/// `store.sqlite` across — the only way to recover events the old box committed but had not
/// published. The replacement then boots holding the *dead* box's generation and reads itself
/// superseded.
///
/// Activation is the seam that tells the two apart, because it is the moment a box is issued its own
/// cloud identity, and the edge refuses a second activation on a box that already holds a credential
/// ([`crate`]'s caller checks the vault first). So this runs exactly once per box, at the only
/// instant "this disk is now a different machine" is a fact rather than a guess — which is
/// ADR-0108's own "a machine that must legitimately hold a newer one is a machine being
/// re-provisioned", made true for a re-provisioning that reuses the data.
///
/// Reported under [`PortName::CloudSync`], like the two lease statements beside it.
fn forget_lease(conn: &Connection, store_id: StoreId) -> Result<(), PortError> {
    conn.execute(
        "DELETE FROM store_lease WHERE store_id = ?1",
        params![store_id.to_string()],
    )
    .map(|_rows| ())
    .map_err(|error| db_error(PortName::CloudSync, error))
}

/// The lease generation the store holds, or `None` if it has never taken one — a box the cloud has
/// never issued a lease to, which is every box until a store is first given one.
fn held_lease(conn: &Connection, store_id: StoreId) -> Result<Option<i64>, PortError> {
    let port = PortName::CloudSync;
    conn.query_row(
        "SELECT generation FROM store_lease WHERE store_id = ?1",
        params![store_id.to_string()],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(|error| db_error(port, error))
}

/// The stored `IntakeRecord` JSON for a `(store, sales_channel, external_reference)`, or `None`
/// (ADR-0064). The store layer deserialises; the writer stays free of `pos_ports` types.
fn look_up_intake(
    conn: &Connection,
    store_id: StoreId,
    sales_channel: &str,
    external_reference: &str,
) -> Result<Option<String>, PortError> {
    let port = PortName::IntakeLedger;
    conn.query_row(
        "SELECT record FROM intake_ledger
         WHERE store_id = ?1 AND sales_channel = ?2 AND external_reference = ?3",
        params![store_id.to_string(), sales_channel, external_reference],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(|error| db_error(port, error))
}

fn snapshot(
    conn: &Connection,
    table: &str,
    store_id: StoreId,
) -> Result<Option<ConfigSnapshot>, PortError> {
    let port = PortName::ConfigStore;
    let sql = format!("SELECT snapshot FROM {table} WHERE store_id = ?1");
    let json: Option<String> = conn
        .query_row(&sql, params![store_id.to_string()], |row| row.get(0))
        .optional()
        .map_err(|error| db_error(port, error))?;
    match json {
        Some(json) => Ok(Some(
            serde_json::from_str(&json).map_err(|error| json_error(port, error))?,
        )),
        None => Ok(None),
    }
}
