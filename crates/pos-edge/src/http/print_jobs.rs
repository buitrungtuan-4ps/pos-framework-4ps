// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The two routes a print agent lives on
//! ([ADR-0112](../../../../docs/adr/0112-print-agents.md)).
//!
//! `GET /api/print/jobs` hands out at most one job per printer the agent owns;
//! `POST /api/print/jobs/{job_id}/ack` says the job is written. There is no third route and no
//! frame on `/ws` — the queue is the only delivery path.
//!
//! # A leased job carries everything the agent needs and nothing it decides
//!
//! ADR-0112 states the agent's whole contract: *open this address, write these bytes, report this
//! id*. So the address, the connection and the capabilities travel **with** the job, resolved here
//! against the live published `devices` node rather than stored on the queue row — a printer that
//! was re-addressed since the job was queued is dialled at where it is now, not where it was. The
//! capabilities are the ones the edge itself assumed when it prepared the document, so an agent
//! cannot hold a second opinion about a printer's column width, and cannot refuse a raster the
//! edge had just drawn for it.
//!
//! A job whose printer is no longer published is skipped rather than handed over: there is nowhere
//! to send it, and it expires at its TTL like any other undeliverable job.
//!
//! # A kick goes only to an agent that says it carries one
//!
//! A claim says what the agent carries, `?kicks_drawer=true`
//! ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decision 6), and the claim
//! records it on [`Printers`], where opening a drawer reads it. An agent built before kicks says
//! nothing, so no kick is queued for it, and one queued before it said otherwise is never handed to
//! it: it could not read the answer, and would print nothing at all. The acknowledgement of a kick
//! is what tells the till waiting on it that the drawer was kicked.
//!
//! # The paired gate, and no second one
//!
//! Both routes carry the paired-device gate **alone**. An agent is an unattended process: nobody is
//! signed in on it, and requiring a sign-in would mean a manager's PIN before every kitchen ticket.
//! That is weaker than the domain routes, and it is not a departure from a uniform norm, because
//! there is not one — five of the edge's `/api/*` routes already carry the paired gate only, and
//! ADR-0112 lists these two joining them. The two *human* acts on a binding, in
//! [`crate::http::print_agent`], carry both gates.
//!
//! What the paired gate buys here is the only thing that matters: the caller is a device this store
//! paired, and the binding decides which terminal it answers for. Nothing in the request names the
//! agent — a request cannot claim to be a terminal it is not bound to, because it does not get to
//! say.
//!
//! # Subscribe, then read, then wait
//!
//! [ADR-0062](../../../../docs/adr/0062-the-relay-wake.md)'s rule, and this module is where it is
//! obeyed: the loop takes a wake subscription, *then* claims, *then* parks. A job enqueued between
//! the read and the park is already accounted for, and a missed signal here is a ticket sitting in
//! the queue while a guest waits at a table.
//!
//! The park is bounded on both axes. `AGENT_PARK` is the deadline; inside it the loop re-reads at
//! `AGENT_PARK / 2` whether or not anything signalled, which is ADR-0062's *"a wake is an
//! optimisation, never the correctness argument"* made mechanical. And one agent parks once: a
//! second concurrent request on the same binding reads and answers rather than parking, so an agent
//! cannot accumulate held connections against the edge.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::extract::{Extension, Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;

use pos_ports::event_store::EventStore;
use pos_ports::printer::{PrintJob, PrinterCapabilities, PrinterConnection};
use pos_proto::ClockSource;
use pos_proto::ids::{DeviceId, EventId};

use crate::app::Edge;
use crate::clock::SystemClock;
use crate::http::{bad_request, parse_ulid};
use crate::print_agent::{AGENT_PARK, CLAIM_LEASE, PrintAgents};
use crate::print_queue::PrintQueue;
use crate::print_wake::PrintWake;
use crate::printing::{Printers, assumed_capabilities, connection_of};

/// The edge (for the published printer a job names), the binding, the queue and the wake, plus who
/// is currently parked.
pub(crate) struct PrintJobDeps<S, A, Q, W> {
    pub(crate) edge: Arc<Edge<S>>,
    pub(crate) agents: A,
    pub(crate) queue: Q,
    pub(crate) wake: W,
    /// The agents holding a parked request right now, so a second one is answered instead.
    ///
    /// In-process and not durable, deliberately: it bounds held sockets on *this* edge, and a
    /// restart that forgets it is a restart that dropped the sockets it was counting.
    parked: Mutex<HashSet<DeviceId>>,
}

/// One leased job, as the agent receives it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct LeasedJob {
    /// The printer to open. Not on the job — a [`PrintJob`] names a *station*, and a receipt has
    /// none at all.
    printer_device_id: String,
    /// Where to open it: a host and port for a network printer, a device path for a directly
    /// attached one ([ADR-0103](../../../../docs/adr/0103-directly-attached-printers.md)).
    address: String,
    /// Which of those it is. The agent picks its transport from this and nothing else.
    connection: PrinterConnection,
    /// What the **edge** assumed this printer can do when it prepared the document below.
    capabilities: PrinterCapabilities,
    /// Unix milliseconds after which this lease lapses and the job returns to the queue. The agent
    /// has until then to write the bytes and acknowledge.
    claim_expires_at: i64,
    /// The finished document. Its `job_id` is what the acknowledgement carries — deliberately not
    /// repeated at this level, because two copies of an id are two things that can disagree.
    job: PrintJob,
}

/// What a claim returned. Always present, possibly empty: an empty park is the ordinary answer.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct LeasedJobs {
    jobs: Vec<LeasedJob>,
}

/// The two routes, over the edge, the binding, the queue and the wake.
pub(crate) fn router<S, A, Q, W>(edge: Arc<Edge<S>>, agents: A, queue: Q, wake: W) -> Router
where
    S: EventStore + Send + Sync + 'static,
    A: PrintAgents + 'static,
    Q: PrintQueue + 'static,
    W: PrintWake + 'static,
{
    Router::new()
        .route("/api/print/jobs", get(claim_print_jobs::<S, A, Q, W>))
        .route(
            "/api/print/jobs/{job_id}/ack",
            post(acknowledge_print_job::<S, A, Q, W>),
        )
        .with_state(Arc::new(PrintJobDeps {
            edge,
            agents,
            queue,
            wake,
            parked: Mutex::new(HashSet::new()),
        }))
}

/// The refusal for a paired device that answers for no terminal.
///
/// `409` rather than `403`: the device's credential is fine and nothing about the request is
/// malformed. What is missing is a binding, which a manager makes at the till — so the answer says
/// that, because the reader is a log an engineer is looking at while a kitchen has no tickets.
fn no_binding() -> Response {
    (
        StatusCode::CONFLICT,
        "this device answers for no print agent; a manager binds one at the till",
    )
        .into_response()
}

/// The `503` for a queue that could not be reached.
fn store_unavailable(what: &'static str) -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, what).into_response()
}

/// Holds an agent's place in the parked set and gives it back on drop.
///
/// A guard rather than a bare insert-and-remove: the handler has several early returns and a
/// `.await` that can be cancelled when the agent hangs up, and a leaked entry would mean that agent
/// never parks again until the edge restarts.
struct ParkedOnce<'a> {
    agent: DeviceId,
    parked: &'a Mutex<HashSet<DeviceId>>,
}

impl<'a> ParkedOnce<'a> {
    /// Takes the place, or `None` when this agent already holds it.
    fn take(parked: &'a Mutex<HashSet<DeviceId>>, agent: DeviceId) -> Option<Self> {
        let mut held = parked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        held.insert(agent).then(|| Self { agent, parked })
    }
}

impl Drop for ParkedOnce<'_> {
    fn drop(&mut self) {
        let mut held = self
            .parked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        held.remove(&self.agent);
    }
}

/// Whether a claim's query says the agent carries a kick: `kicks_drawer=true`, and nothing else
/// reads as yes.
fn carries_kick(query: Option<&str>) -> bool {
    query.is_some_and(|query| query.split('&').any(|pair| pair == "kicks_drawer=true"))
}

/// Renders a claim's result, or the `503` a failed claim gets.
///
/// `can_rasterise` is the dispatching [`Printers`]', so the capabilities handed to the agent are
/// the ones the document was prepared under. A composition with no dispatcher — a route test — is
/// `false`, which is the truth for it. `carries_kick` is what this claim said; a kick is never
/// handed to an agent that did not say it.
async fn claim_now<S, Q: PrintQueue>(
    edge: &Edge<S>,
    queue: &Q,
    agent: DeviceId,
    now_ms: i64,
    (can_rasterise, carries_kick): (bool, bool),
) -> Result<Vec<LeasedJob>, Response>
where
    S: EventStore + Send + Sync,
{
    let lease_ms = i64::try_from(CLAIM_LEASE.as_millis()).unwrap_or(i64::MAX);
    let claimed = match queue
        .claim(agent, now_ms, now_ms.saturating_add(lease_ms))
        .await
    {
        Ok(claimed) => claimed,
        Err(error) => {
            tracing::warn!(%agent, %error, "a print agent could not claim from the queue");
            return Err(store_unavailable("the print queue is unavailable"));
        }
    };
    // Read once, so every job in this answer is resolved against one snapshot of the node.
    let session = edge.session();
    Ok(claimed
        .into_iter()
        .filter_map(|job| {
            if job.job.document.is_kick() && !carries_kick {
                // Leased by the queue, never handed over: it expires at its short TTL.
                tracing::warn!(%agent, "a kick was withheld from an agent that does not carry one");
                return None;
            }
            let Some(printer) = session
                .devices
                .devices()
                .iter()
                .find(|device| device.device_id == job.printer)
            else {
                // Unpublished since the job was queued. There is nowhere to send it, so it is left
                // to expire rather than handed over with an address made up here.
                tracing::warn!(
                    printer = %job.printer,
                    %agent,
                    "a queued job names a printer this store no longer publishes"
                );
                return None;
            };
            Some(LeasedJob {
                printer_device_id: job.printer.to_string(),
                address: printer.address.clone(),
                connection: connection_of(printer),
                capabilities: assumed_capabilities(printer, can_rasterise),
                claim_expires_at: job.claim_expires_ms,
                job: job.job,
            })
        })
        .collect())
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/print/jobs",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the print queue the print agent drains"))),
    params(
        ("kicks_drawer" = Option<bool>, Query, description = "`true` when the agent carries a drawer kick. \
                                                              Anything else reads as no"),
    ),
    responses(
        (status = 200, body = LeasedJobs, description = "`jobs`: at most one per printer the agent owns, each with the \
                                      printer's address, connection and capabilities, when its lease lapses, \
                                      and the document. Empty when nothing arrived while the request was \
                                      parked"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 409, description = "This device answers for no print agent; a manager binds one at the \
                                      till"),
        (status = 503, description = "The binding or the print queue could not be read"),
    ),
    tag = "printing",
))]
/// An agent asks for work, parking for up to [`AGENT_PARK`] if there is none.
pub(super) async fn claim_print_jobs<S, A, Q, W>(
    State(deps): State<Arc<PrintJobDeps<S, A, Q, W>>>,
    Extension(device): Extension<DeviceId>,
    RawQuery(query): RawQuery,
    printers: Option<Extension<Arc<Printers>>>,
) -> Response
where
    S: EventStore + Send + Sync,
    A: PrintAgents,
    Q: PrintQueue,
    W: PrintWake,
{
    let printers = printers.map(|Extension(printers)| printers);
    let said = (
        printers
            .as_ref()
            .is_some_and(|printers| printers.can_rasterise()),
        carries_kick(query.as_deref()),
    );
    let agent = match resolve(&deps.agents, device).await {
        Some(Ok(agent)) => agent,
        Some(Err(response)) => return response,
        None => return no_binding(),
    };
    let now_ms = SystemClock.now().as_milliseconds_since_epoch();

    // Housekeeping before the read, so a claim never leases a job past its TTL. Cheap, and it is
    // the only thing that runs on a schedule the queue can rely on: the agent asks constantly, and
    // an edge with no agent has no queue to sweep.
    if let Err(error) = deps.queue.expire(now_ms).await {
        tracing::warn!(%error, "expired print jobs could not be swept");
    }
    // Asking for work is what proves liveness, so it is what writes it — and it never *creates* a
    // binding, so a manager's revoke that lands mid-claim wins. `false` means exactly that.
    match deps.agents.heard_from(agent, device, now_ms).await {
        Ok(true) => {}
        Ok(false) => return no_binding(),
        Err(error) => {
            tracing::warn!(%agent, %error, "a print agent's liveness could not be recorded");
            return store_unavailable("the store could not record the agent");
        }
    }
    // What the agent carries, recorded by the same act as its liveness, once the binding has said
    // which terminal it is.
    if let Some(printers) = printers.as_ref() {
        printers.heard_from_agent(agent, said.1);
    }

    // One park per agent. A second concurrent request reads once and answers, held socket or not.
    let Some(_parked) = ParkedOnce::take(&deps.parked, agent) else {
        return match claim_now(&deps.edge, &deps.queue, agent, now_ms, said).await {
            Ok(jobs) => (StatusCode::OK, Json(LeasedJobs { jobs })).into_response(),
            Err(response) => response,
        };
    };

    // The re-read interval is derived, never declared: a separate constant could be set to a value
    // that computes to zero re-reads and silently removes the fallback.
    let step = AGENT_PARK / 2;
    let mut remaining = AGENT_PARK;
    loop {
        // Subscribe, *then* read, never the other way round (ADR-0062).
        let subscription = deps.wake.subscribe(agent);
        let jobs = match claim_now(
            &deps.edge,
            &deps.queue,
            agent,
            SystemClock.now().as_milliseconds_since_epoch(),
            said,
        )
        .await
        {
            Ok(jobs) => jobs,
            Err(response) => return response,
        };
        if !jobs.is_empty() || remaining.is_zero() {
            return (StatusCode::OK, Json(LeasedJobs { jobs })).into_response();
        }
        let slice = step.min(remaining);
        // Either outcome leads to the same re-read; which one it was is what tells an operator
        // whether the wake or the fallback timer is doing the work.
        let woke = deps.wake.wait(subscription, slice).await;
        tracing::debug!(%agent, ?woke, "a parked print agent woke");
        remaining = remaining.saturating_sub(slice);
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/print/jobs/{job_id}/ack",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the print agent confirms a job it printed"))),
    params(
        ("job_id" = String, Path, description = "The print job's id, a ULID"),
    ),
    responses(
        (status = 204, description = "Acknowledged: the job is written"),
        (status = 400, description = "`job_id` is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 409, description = "This device answers for no print agent; a manager binds one at the \
                                      till"),
        (status = 503, description = "The binding or the print queue could not be read"),
    ),
    tag = "printing",
))]
/// An agent reports a job written.
pub(super) async fn acknowledge_print_job<S, A, Q, W>(
    State(deps): State<Arc<PrintJobDeps<S, A, Q, W>>>,
    Extension(device): Extension<DeviceId>,
    Path(job_id): Path<String>,
    printers: Option<Extension<Arc<Printers>>>,
) -> Response
where
    S: EventStore + Send + Sync,
    A: PrintAgents,
    Q: PrintQueue,
    W: PrintWake,
{
    let agent = match resolve(&deps.agents, device).await {
        Some(Ok(agent)) => agent,
        Some(Err(response)) => return response,
        None => return no_binding(),
    };
    let Some(job) = parse_ulid(&job_id).map(EventId::new) else {
        return bad_request("job_id must be a ULID");
    };
    match deps.queue.acknowledge(job, agent).await {
        Ok(deleted) => {
            // The job's identifier and its fate, never its content: a document may carry a buyer's
            // name and tax code (`pos_ports::printer`).
            tracing::info!(%job, %agent, deleted, "a print agent acknowledged a job");
            // A kick a till is waiting on is answered by this: the agent wrote it.
            if deleted && let Some(Extension(printers)) = printers.as_ref() {
                printers.acknowledged(job);
            }
            // `204` either way. `false` is an acknowledgement that arrived after the job expired,
            // or a second time after a lost reply, and the agent's next move is the same in all
            // three cases — telling it which would only enumerate what the queue holds.
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => {
            tracing::warn!(%job, %agent, %error, "a print job could not be acknowledged");
            store_unavailable("the print queue is unavailable")
        }
    }
}

/// The terminal this device answers for: `None` for no binding, `Err` for a store that would not say.
///
/// Shared by both routes because both start with the same question, and because answering "no
/// binding" when the store is merely unreachable would tell an agent to stop asking.
async fn resolve<A: PrintAgents>(
    agents: &A,
    device: DeviceId,
) -> Option<Result<DeviceId, Response>> {
    match agents.agent_for(device).await {
        Ok(agent) => agent.map(Ok),
        Err(error) => {
            tracing::warn!(%device, %error, "a print agent binding could not be read");
            Some(Err(store_unavailable(
                "the store could not read the binding",
            )))
        }
    }
}
