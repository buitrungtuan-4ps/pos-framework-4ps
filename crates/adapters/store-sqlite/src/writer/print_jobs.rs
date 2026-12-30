// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The print queue and the agents that take jobs from it.

use pos_ports::{PortError, PortName};
use rusqlite::{Connection, OptionalExtension, params};

use super::db_error;

/// A job the edge has rendered and is handing to an agent's queue
/// ([ADR-0112](../../../../../docs/adr/0112-print-agents.md)).
///
/// The document arrives pre-serialised to JSON, like [`super::IntakeWrite`] and [`super::SubjectWrite`], so the
/// writer thread stays free of `pos_ports` types — and so this file never has to know that the JSON
/// it is moving is a receipt that may name a buyer.
#[derive(Debug, Clone)]
pub struct QueuedPrintJob {
    /// The idempotency key, and this table's primary key.
    pub job_id: String,
    /// Which store.
    pub store_id: String,
    /// The printer the bytes are for.
    pub printer_device_id: String,
    /// The agent whose transport reaches that printer.
    pub agent_device_id: String,
    /// The rendered `PrintJob`, as JSON.
    pub document: String,
}

/// A job an agent has just claimed, with the lease it holds it under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedPrintJob {
    /// The id the agent acknowledges with.
    pub job_id: String,
    /// The printer to open.
    pub printer_device_id: String,
    /// The rendered `PrintJob`, as JSON.
    pub document: String,
    /// Unix ms after which an unacknowledged claim lapses and the job is claimable again.
    pub claim_expires_at: i64,
}

/// What an enqueue did.
///
/// There is deliberately no `AgentUnavailable` here. That refusal is decided *before* this table is
/// touched, from the agent binding and the last time it was heard from — facts the queue does not
/// hold — and the ordering matters: a queue must not start building behind a box that is not there.
/// This type reports only what the table itself can decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintEnqueue {
    /// The row is written.
    Queued,
    /// That printer already holds its full allowance of unexpired jobs. Nothing was written.
    ///
    /// Not a dead agent — that is refused earlier. This is a *live* agent whose printer is not
    /// consuming: paper out, cover open, a write that errors and a job that returns to the queue at
    /// the claim lease, while the till keeps firing.
    QueueFull,
    /// A job with this id is already queued, so nothing was written and nothing was duplicated.
    ///
    /// `job_id` is the idempotency key, so a redelivered enqueue is the same ticket, not a second
    /// one. The primary key is what enforces it; this is the outcome the caller sees.
    AlreadyQueued,
}

/// What a claim on a terminal's print-agent identity did (ADR-0112).
///
/// The binding is exclusive in both directions, and the two refusals are kept apart because they
/// send an operator to different places: one says *that terminal is already answered for*, the other
/// says *this device already answers for something else*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintAgentClaim {
    /// The device now holds the agent identity. Also the answer when it already held it — claiming
    /// twice from the same box is a refresh, not a conflict, so an agent that restarts and re-claims
    /// does not need a manager a second time.
    Bound,
    /// Another paired device holds this terminal. Refused rather than promoted: two devices holding
    /// one identity both claim from the same queue, so each ticket prints once — on whichever box
    /// grabbed it — and half the kitchen's tickets end up somewhere nobody is looking.
    HeldByAnotherDevice,
    /// This device already holds a *different* terminal. A terminal is a machine and so is a paired
    /// device; answering for two would invent a machine that is not in the shop. Release first.
    DeviceHoldsAnotherAgent,
}

/// A terminal's binding as the enqueue needs to read it: who holds it, and when they last asked for
/// work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintAgentStanding {
    /// The paired device answering for this terminal.
    pub paired_device_id: String,
    /// Unix ms of the agent's last claim. The enqueue compares it against the silence threshold.
    pub last_seen_at: i64,
}

/// Every binding in the store, each with the queued job that has waited longest behind it
/// ([ADR-0112](../../../../../docs/adr/0112-print-agents.md)).
///
/// One row per *binding*, never per job: this answers "is anything stuck behind this terminal", and
/// the oldest unacknowledged job is the only job that can answer it. A binding with an empty queue
/// still appears, because "this agent exists and has nothing waiting" is the good answer and the
/// console must be able to tell it from "no agent here at all".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintAgentBacklog {
    /// The terminal the console created and a manager bound.
    pub agent_device_id: String,
    /// The paired device answering for it.
    pub paired_device_id: String,
    /// Unix ms at which the oldest still-unacknowledged job was queued, or `None` if nothing is
    /// waiting. An acknowledgement deletes its row, so a row that is still here is a ticket that has
    /// not been printed.
    pub oldest_queued_at: Option<i64>,
}

/// Puts a rendered job on an agent's queue, unless that printer is already at `cap`
/// ([ADR-0112](../../../../../docs/adr/0112-print-agents.md)).
///
/// **The cap is counted per printer and over unexpired rows only.** Per printer, because one jammed
/// kitchen printer must not consume the receipt printer's budget on the same terminal. Over unexpired
/// rows, because a job past its TTL is already dead — counting it would refuse a healthy printer on
/// the strength of tickets nobody will ever collect.
///
/// **The count and the insert are one transaction.** Two enqueues racing on the same printer could
/// otherwise both read `cap - 1` and both write. The single writer thread already serialises them,
/// but the transaction is what makes that a property of the statement rather than of the thread that
/// happens to run it.
///
/// A second enqueue of the same `job_id` writes nothing and reports [`PrintEnqueue::AlreadyQueued`]:
/// the id is the idempotency key, so a redelivery is the same ticket.
pub(super) fn enqueue_print_job(
    conn: &Connection,
    job: &QueuedPrintJob,
    queued_at_ms: i64,
    expires_at_ms: i64,
    cap: u32,
) -> Result<PrintEnqueue, PortError> {
    let port = PortName::PrinterDriver;
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| db_error(port, error))?;
    let queued: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM print_jobs WHERE printer_device_id = ?1 AND expires_at > ?2",
            params![job.printer_device_id, queued_at_ms],
            |row| row.get(0),
        )
        .map_err(|error| db_error(port, error))?;
    if queued >= i64::from(cap) {
        return Ok(PrintEnqueue::QueueFull);
    }
    let written = tx
        .execute(
            "INSERT INTO print_jobs
                 (job_id, store_id, printer_device_id, agent_device_id, document,
                  queued_at, expires_at, claim_expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
             ON CONFLICT (job_id) DO NOTHING",
            params![
                job.job_id,
                job.store_id,
                job.printer_device_id,
                job.agent_device_id,
                job.document,
                queued_at_ms,
                expires_at_ms,
            ],
        )
        .map_err(|error| db_error(port, error))?;
    tx.commit().map_err(|error| db_error(port, error))?;
    if written == 0 {
        return Ok(PrintEnqueue::AlreadyQueued);
    }
    Ok(PrintEnqueue::Queued)
}

/// Leases the oldest unexpired, claimable job for **each** printer this agent owns
/// ([ADR-0112](../../../../../docs/adr/0112-print-agents.md)).
///
/// One job per printer, never one job per agent: ESC/POS is a byte stream and two concurrent writers
/// to one printer interleave garbage, so a printer holds at most one job in doubt at a time — which
/// is also what lets an agent persist a single last-written id per printer rather than a history. But
/// a jammed device must not stall its neighbours, so an agent with three printers may hold three
/// jobs, one each.
///
/// A job is claimable when it has not expired **and** either was never claimed or its claim has
/// lapsed. The lapse is what stops an agent that died holding a job from holding it forever.
///
/// The `GROUP BY` picks the oldest per printer by `MIN(queued_at)`; SQLite's bare-column rule returns
/// the row that minimum came from, which is exactly the row wanted. Selection and lease are one
/// transaction, so two agents cannot both lease the same row.
pub(super) fn claim_print_jobs(
    conn: &Connection,
    agent_device_id: &str,
    now_ms: i64,
    claim_expires_at_ms: i64,
) -> Result<Vec<ClaimedPrintJob>, PortError> {
    let port = PortName::PrinterDriver;
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| db_error(port, error))?;
    let claimable: Vec<(String, String, String)> = {
        let mut statement = tx
            .prepare(
                // The `NOT IN` is the one-at-a-time rule, and it is not the same as excluding the
                // claimed row. Filter only the row and a printer holding a live claim simply yields
                // its *next* job — two jobs in flight to one print head, which on a byte stream is
                // interleaved garbage. So a printer with any unexpired live claim is skipped whole.
                "SELECT job_id, printer_device_id, document, MIN(queued_at)
                 FROM print_jobs
                 WHERE agent_device_id = ?1
                   AND expires_at > ?2
                   AND (claim_expires_at IS NULL OR claim_expires_at <= ?2)
                   AND printer_device_id NOT IN (
                       SELECT printer_device_id FROM print_jobs
                       WHERE agent_device_id = ?1
                         AND expires_at > ?2
                         AND claim_expires_at > ?2
                   )
                 GROUP BY printer_device_id",
            )
            .map_err(|error| db_error(port, error))?;
        let rows = statement
            .query_map(params![agent_device_id, now_ms], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(|error| db_error(port, error))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| db_error(port, error))?
    };
    let mut claimed = Vec::with_capacity(claimable.len());
    for (job_id, printer_device_id, document) in claimable {
        tx.execute(
            "UPDATE print_jobs SET claim_expires_at = ?2 WHERE job_id = ?1",
            params![job_id, claim_expires_at_ms],
        )
        .map_err(|error| db_error(port, error))?;
        claimed.push(ClaimedPrintJob {
            job_id,
            printer_device_id,
            document,
            claim_expires_at: claim_expires_at_ms,
        });
    }
    tx.commit().map_err(|error| db_error(port, error))?;
    Ok(claimed)
}

/// Deletes an acknowledged job, reporting whether it was still there
/// ([ADR-0112](../../../../../docs/adr/0112-print-agents.md)).
///
/// `false` is not an error and is a case that happens in service: an acknowledgement that arrives
/// after the job expired, or a second acknowledgement of a job whose first one was lost on the wire
/// and redelivered. Both mean *the queue no longer holds this*, which is what the agent wanted, so
/// the caller reports success either way and this value is for the log.
pub(super) fn acknowledge_print_job(
    conn: &Connection,
    job_id: &str,
    agent_device_id: &str,
) -> Result<bool, PortError> {
    let port = PortName::PrinterDriver;
    let deleted = conn
        .execute(
            "DELETE FROM print_jobs WHERE job_id = ?1 AND agent_device_id = ?2",
            params![job_id, agent_device_id],
        )
        .map_err(|error| db_error(port, error))?;
    Ok(deleted > 0)
}

/// Deletes every job past its TTL, reporting how many
/// ([ADR-0112](../../../../../docs/adr/0112-print-agents.md)).
///
/// Deleted rather than delivered late, and that is the whole argument for the TTL: a ticket printed
/// an hour late is cooked against a bill that settled and walks out to a table that left, which costs
/// the food twice. A ticket that visibly failed is a cashier reading a refusal while the guest is
/// still standing there.
pub(super) fn expire_print_jobs(conn: &Connection, now_ms: i64) -> Result<u64, PortError> {
    let port = PortName::PrinterDriver;
    let deleted = conn
        .execute(
            "DELETE FROM print_jobs WHERE expires_at <= ?1",
            params![now_ms],
        )
        .map_err(|error| db_error(port, error))?;
    Ok(deleted as u64)
}

/// Binds a terminal's agent identity to a paired device, or reports why it cannot (ADR-0112).
///
/// Re-claiming from the device that already holds it refreshes `last_seen_at` and answers `Bound`.
/// That is not laxity: an agent that restarts and re-claims must not need a manager at the box a
/// second time, and the identity it is asking for is the one it already has.
///
/// The two refusals are read off the table rather than guessed from a failed insert, because the
/// caller has to tell an operator *which* thing is in the way — the terminal is answered for, or
/// this box is. Both directions are also constraints in the schema, so a race that slipped past
/// these reads still cannot write a second holder.
pub(super) fn claim_print_agent(
    conn: &Connection,
    agent_device_id: &str,
    paired_device_id: &str,
    now_ms: i64,
) -> Result<PrintAgentClaim, PortError> {
    let port = PortName::PrinterDriver;
    let holder: Option<String> = conn
        .query_row(
            "SELECT paired_device_id FROM print_agents WHERE agent_device_id = ?1",
            params![agent_device_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| db_error(port, error))?;
    if let Some(holder) = holder.as_deref()
        && holder != paired_device_id
    {
        return Ok(PrintAgentClaim::HeldByAnotherDevice);
    }
    let held: Option<String> = conn
        .query_row(
            "SELECT agent_device_id FROM print_agents WHERE paired_device_id = ?1",
            params![paired_device_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| db_error(port, error))?;
    if let Some(held) = held.as_deref()
        && held != agent_device_id
    {
        return Ok(PrintAgentClaim::DeviceHoldsAnotherAgent);
    }
    conn.execute(
        "INSERT INTO print_agents (agent_device_id, paired_device_id, bound_at, last_seen_at) \
         VALUES (?1, ?2, ?3, ?3) \
         ON CONFLICT(agent_device_id) DO UPDATE SET last_seen_at = ?3",
        params![agent_device_id, paired_device_id, now_ms],
    )
    .map_err(|error| db_error(port, error))?;
    Ok(PrintAgentClaim::Bound)
}

/// Releases a binding, returning whether this device actually held it.
///
/// Scoped to the holder: a device cannot release an identity it does not hold, which is the same
/// rule the claim enforces read from the other end. A release that matched nothing answers `false`
/// and changes nothing, so a retried revoke is idempotent rather than an error.
///
/// Jobs already queued for this agent are deliberately **not** deleted. They expire on their own TTL,
/// and a replacement terminal claiming the same identity picks up what is still live — which is what
/// makes "a release is how a dead terminal is replaced" work rather than costing a service's tickets.
pub(super) fn revoke_print_agent(
    conn: &Connection,
    agent_device_id: &str,
    paired_device_id: &str,
) -> Result<bool, PortError> {
    let port = PortName::PrinterDriver;
    let removed = conn
        .execute(
            "DELETE FROM print_agents WHERE agent_device_id = ?1 AND paired_device_id = ?2",
            params![agent_device_id, paired_device_id],
        )
        .map_err(|error| db_error(port, error))?;
    Ok(removed == 1)
}

/// Stamps `last_seen_at` on an existing binding, reporting whether one was there.
///
/// An `UPDATE`, deliberately, where [`claim_print_agent`] is an upsert. This runs on every claim
/// against the queue — the act that proves liveness — and a claim can race a manager revoking the
/// binding at the till. An upsert here would resurrect the binding the manager just released, which
/// is the one thing a revoke has to be able to guarantee. Nothing found means nothing written.
pub(super) fn touch_print_agent(
    conn: &Connection,
    agent_device_id: &str,
    paired_device_id: &str,
    now_ms: i64,
) -> Result<bool, PortError> {
    let port = PortName::PrinterDriver;
    let stamped = conn
        .execute(
            "UPDATE print_agents SET last_seen_at = ?3 \
             WHERE agent_device_id = ?1 AND paired_device_id = ?2",
            params![agent_device_id, paired_device_id, now_ms],
        )
        .map_err(|error| db_error(port, error))?;
    Ok(stamped == 1)
}

/// The terminal identity a paired device answers for, if any.
///
/// The first thing every agent route does: a request arrives carrying a paired device, and the
/// route has to turn that into the agent whose queue it may read.
pub(super) fn print_agent_for_device(
    conn: &Connection,
    paired_device_id: &str,
) -> Result<Option<String>, PortError> {
    let port = PortName::PrinterDriver;
    conn.query_row(
        "SELECT agent_device_id FROM print_agents WHERE paired_device_id = ?1",
        params![paired_device_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| db_error(port, error))
}

/// Who holds a terminal and when they last asked for work, or `None` if nobody holds it.
///
/// The enqueue's first question (ADR-0112): an unclaimed agent, or one silent past the threshold,
/// is refused before the queue is touched, because a queue must not start building behind a box that
/// is not there.
pub(super) fn print_agent_standing(
    conn: &Connection,
    agent_device_id: &str,
) -> Result<Option<PrintAgentStanding>, PortError> {
    let port = PortName::PrinterDriver;
    conn.query_row(
        "SELECT paired_device_id, last_seen_at FROM print_agents WHERE agent_device_id = ?1",
        params![agent_device_id],
        |row| {
            Ok(PrintAgentStanding {
                paired_device_id: row.get(0)?,
                last_seen_at: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(|error| db_error(port, error))
}

/// Every binding in the store, each with the instant its oldest unacknowledged job was queued.
///
/// A `LEFT JOIN`, deliberately: a bound agent with nothing waiting is a row carrying `NULL`, not a
/// missing row. The console's question is *which terminals have an agent, and is anything stuck
/// behind one* — an inner join would answer only the second half, and a healthy agent would look
/// exactly like a terminal nobody ever bound.
///
/// Expired jobs are excluded on the same clock the claim uses, so a job the TTL has already given up
/// on cannot keep an alert alive after the ticket it was about stopped mattering.
pub(super) fn print_agent_backlogs(
    conn: &Connection,
    now_ms: i64,
) -> Result<Vec<PrintAgentBacklog>, PortError> {
    let port = PortName::PrinterDriver;
    let mut statement = conn
        .prepare(
            "SELECT a.agent_device_id, a.paired_device_id, MIN(j.queued_at) \
             FROM print_agents a \
             LEFT JOIN print_jobs j \
               ON j.agent_device_id = a.agent_device_id AND j.expires_at > ?1 \
             GROUP BY a.agent_device_id, a.paired_device_id \
             ORDER BY a.agent_device_id",
        )
        .map_err(|error| db_error(port, error))?;
    let rows = statement
        .query_map(params![now_ms], |row| {
            Ok(PrintAgentBacklog {
                agent_device_id: row.get(0)?,
                paired_device_id: row.get(1)?,
                oldest_queued_at: row.get(2)?,
            })
        })
        .map_err(|error| db_error(port, error))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| db_error(port, error))
}
