// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Claiming and releasing a terminal's print-agent identity, and the read the till's Devices screen
//! draws them from ([ADR-0112](../../../../docs/adr/0112-print-agents.md)).
//!
//! Three routes, and they carry **both** gates: a paired device *and* an employee signed in on it
//! holding [`Permission::ManageDevices`]. Binding a terminal is a managerial act performed in front
//! of the machine, not something a process does on its own behalf — so unlike the agent's own
//! claim-and-acknowledge routes, which an unattended process calls and which therefore carry the
//! paired gate alone, these sit with the rest of the domain surface. The read carries the same two
//! because it is the binding screen's: who may bind is who needs to see what is bound.
//!
//! The permission is checked here rather than at a decide, because a binding produces no event: it
//! is durable edge-local state, like the pairing it records against, not a fact about the business.
//!
//! This module carries its own router and state for the reason [`crate::http::counter`] does:
//! [`PrintAgents`] returns `impl Future` and is not dyn-compatible, so it cannot be erased into the
//! shared `Arc<Edge<S>>` state the other domain routes use.

use std::sync::Arc;

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use pos_core::decision::Actor;
use pos_core::permission::Permission;
use pos_ports::event_store::EventStore;
use pos_proto::ClockSource;

use crate::app::Edge;
use crate::clock::SystemClock;
use crate::http::{ERROR_REASON_HEADER, bad_request, parse_ulid};
use crate::print_agent::{AgentClaim, PrintAgents};
use crate::printing::published_terminals;

/// The edge (for the roster the permission is read from) and the binding record.
pub(crate) struct PrintAgentDeps<S, A> {
    pub(crate) edge: Arc<Edge<S>>,
    pub(crate) agents: A,
}

/// The terminal a device is claiming or releasing, named by its cloud-approved device id.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(super) struct AgentRequest {
    /// The `TERMINAL` entry's id, as it appears in the published `devices` node.
    agent_device_id: String,
}

/// What the claim did, in the vocabulary the till renders.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct AgentResponse {
    /// `BOUND`, `HELD_BY_ANOTHER_DEVICE` or `DEVICE_HOLDS_ANOTHER_AGENT`.
    outcome: &'static str,
}

/// The store's terminals, as the till's **This device** card lists them.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct TerminalsResponse {
    /// The published `TERMINAL` entries, in the order the `devices` node lists them.
    terminals: Vec<TerminalResponse>,
    /// The terminal **this** device holds when the `devices` node does not list it, which a release
    /// names. Absent when this device holds a listed terminal or none.
    ///
    /// A claim does not look the terminal up in the node, so a device can be bound by hand to an id
    /// the node does not list. Without this the card says the device is none of the store's tills, a
    /// bind answers that it is already another, and nothing on a screen can release it. Only ever
    /// the caller's own binding: never another device's, and never a person.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    unlisted_agent_device_id: Option<String>,
}

/// One published terminal, and whether a device holds it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct TerminalResponse {
    /// The `TERMINAL` entry's id, which a claim and a release name.
    agent_device_id: String,
    /// The name the console gave the terminal.
    name: String,
    /// `THIS_DEVICE`, `ANOTHER_DEVICE` or `NONE`: never which other device.
    held: &'static str,
}

/// The three routes, over the edge and the binding record.
pub(crate) fn router<S, A>(edge: Arc<Edge<S>>, agents: A) -> Router
where
    S: EventStore + Send + Sync + 'static,
    A: PrintAgents + 'static,
{
    Router::new()
        .route(
            "/api/print/agent",
            get(list_terminals::<S, A>).post(claim_print_agent::<S, A>),
        )
        .route("/api/print/agent/revoke", post(release_print_agent::<S, A>))
        .with_state(Arc::new(PrintAgentDeps { edge, agents }))
}

/// Whether the signed-in person may manage devices on this box.
///
/// Read from the roster the cloud published, never from anything the request carried: the store
/// authorises against the set the console published and invents nothing (ADR-0070).
fn may_manage_devices<S>(edge: &Edge<S>, actor: Actor) -> bool {
    edge.session()
        .staff
        .grants(actor.employee_id, Permission::ManageDevices)
}

/// The refusal a person without the permission gets.
///
/// `403` rather than `401`: the device is paired and somebody *is* signed in, so sending the till
/// back to the sign-in screen would be the wrong instruction. What is missing is standing, and the
/// answer says whose, under the `PERMISSION_DENIED` token the till translates (ADR-0137).
fn needs_manage_devices() -> Response {
    (
        StatusCode::FORBIDDEN,
        [(ERROR_REASON_HEADER, "PERMISSION_DENIED")],
        "binding a print agent needs a manager signed in on this device",
    )
        .into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/print/agent",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("admin.device.manage"))),
    responses(
        (status = 200, body = TerminalsResponse, description = "The store's published terminals, each held by this device, another \
                                      device or nobody, never naming which other device; and the terminal \
                                      this device holds that the `devices` node does not list, if any"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or the \
                                      person's role does not grant managing devices"),
        (status = 503, description = "The binding record could not be read"),
    ),
    tag = "printing",
))]
/// `GET /api/print/agent`: the store's published terminals, each held by this device, another
/// device or nobody, and the terminal this device holds if the node does not list it.
///
/// What the till's **This device** card is drawn from. It answers *another device* and never which
/// one, and nothing about when an agent last asked for work: a paired device's id would enumerate
/// the store's pairings, and the card needs neither. It tells the manager no more than a refused
/// claim (`HELD_BY_ANOTHER_DEVICE`) already would.
///
/// Read from the published node and the binding record as they stand, so a terminal the console
/// has not published is not listed, whatever the record holds: this device's own binding to one is
/// named apart, so the card can release it.
pub(super) async fn list_terminals<S, A>(
    State(deps): State<Arc<PrintAgentDeps<S, A>>>,
    Extension(actor): Extension<Actor>,
) -> Response
where
    S: EventStore + Send + Sync,
    A: PrintAgents,
{
    if !may_manage_devices(&deps.edge, actor) {
        return needs_manage_devices();
    }
    let session = deps.edge.session();
    let mut terminals = Vec::new();
    for terminal in published_terminals(&session.devices) {
        let held = match deps.agents.standing(terminal.device_id).await {
            Ok(Some(standing)) if standing.paired_device == actor.device_id => "THIS_DEVICE",
            Ok(Some(_)) => "ANOTHER_DEVICE",
            Ok(None) => "NONE",
            Err(error) => {
                tracing::warn!(%error, "could not read a print-agent binding");
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "the store could not read the binding",
                )
                    .into_response();
            }
        };
        terminals.push(TerminalResponse {
            agent_device_id: terminal.device_id.to_string(),
            name: terminal.name.as_str().to_owned(),
            held,
        });
    }
    // Asked of this device only: another device's binding to a terminal the node does not list
    // stays unreported, as the read never says which other device holds anything.
    let unlisted_agent_device_id = match deps.agents.agent_for(actor.device_id).await {
        Ok(holds) => holds
            .filter(|agent| {
                !published_terminals(&session.devices).any(|terminal| terminal.device_id == *agent)
            })
            .map(|agent| agent.to_string()),
        Err(error) => {
            tracing::warn!(%error, "could not read a print-agent binding");
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "the store could not read the binding",
            )
                .into_response();
        }
    };
    Json(TerminalsResponse {
        terminals,
        unlisted_agent_device_id,
    })
    .into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/print/agent",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("admin.device.manage"))),
    request_body(
        content = AgentRequest, description = "`agent_device_id`, the id of a `TERMINAL` entry the store's `devices` node publishes",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = AgentResponse, description = "`outcome`: `BOUND`, `HELD_BY_ANOTHER_DEVICE` or \
                                      `DEVICE_HOLDS_ANOTHER_AGENT`"),
        (status = 400, description = "`agent_device_id` is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or the \
                                      person's role does not grant managing devices"),
        (status = 503, description = "The binding could not be recorded"),
    ),
    tag = "printing",
))]
/// A paired device claims a terminal's agent identity, exclusively.
pub(super) async fn claim_print_agent<S, A>(
    State(deps): State<Arc<PrintAgentDeps<S, A>>>,
    Extension(actor): Extension<Actor>,
    extensions: axum::http::Extensions,
    Json(request): Json<AgentRequest>,
) -> Response
where
    S: EventStore + Send + Sync,
    A: PrintAgents,
{
    if !may_manage_devices(&deps.edge, actor) {
        return needs_manage_devices();
    }
    let Some(agent) = parse_ulid(&request.agent_device_id).map(pos_proto::ids::DeviceId::new)
    else {
        return bad_request("agent_device_id must be a ULID");
    };
    let now = SystemClock.now().as_milliseconds_since_epoch();
    match deps.agents.claim(agent, actor.device_id, now).await {
        Ok(outcome) => {
            // The identities and the outcome, never a document or a person: this log line is read by
            // whoever is working out why a terminal is not printing.
            tracing::info!(
                %agent,
                device = %actor.device_id,
                outcome = ?outcome,
                "a device claimed a print agent"
            );
            // Binding a device again releases its kiosk address lock (ADR-0283 decision 2): a
            // manager is moving it, and its next kiosk request locks it where it now is.
            if outcome == AgentClaim::Bound
                && let Some(lock) = extensions.get::<Arc<super::kiosk_lock::KioskLock>>()
            {
                lock.release(actor.device_id);
            }
            let outcome = match outcome {
                AgentClaim::Bound => "BOUND",
                AgentClaim::HeldByAnotherDevice => "HELD_BY_ANOTHER_DEVICE",
                AgentClaim::DeviceHoldsAnotherAgent => "DEVICE_HOLDS_ANOTHER_AGENT",
            };
            // `200` for all three: every one of them is a decided answer about the binding, and the
            // two refusals are states of the store rather than faults in the request. The till reads
            // `outcome` and says which.
            (StatusCode::OK, Json(AgentResponse { outcome })).into_response()
        }
        Err(error) => {
            tracing::warn!(%error, "could not record a print-agent claim");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "the store could not record the binding",
            )
                .into_response()
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/print/agent/revoke",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("admin.device.manage"))),
    request_body(
        content = AgentRequest, description = "`agent_device_id`, the id of a `TERMINAL` entry the store's `devices` node publishes",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Released, or this device did not hold it: the answer does not say \
                                      which"),
        (status = 400, description = "`agent_device_id` is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or the \
                                      person's role does not grant managing devices"),
        (status = 503, description = "The binding could not be released"),
    ),
    tag = "printing",
))]
/// A paired device releases the identity it holds — how a dead terminal is replaced.
pub(super) async fn release_print_agent<S, A>(
    State(deps): State<Arc<PrintAgentDeps<S, A>>>,
    Extension(actor): Extension<Actor>,
    Json(request): Json<AgentRequest>,
) -> Response
where
    S: EventStore + Send + Sync,
    A: PrintAgents,
{
    if !may_manage_devices(&deps.edge, actor) {
        return needs_manage_devices();
    }
    let Some(agent) = parse_ulid(&request.agent_device_id).map(pos_proto::ids::DeviceId::new)
    else {
        return bad_request("agent_device_id must be a ULID");
    };
    match deps.agents.revoke(agent, actor.device_id).await {
        Ok(released) => {
            tracing::info!(%agent, device = %actor.device_id, released, "a device released a print agent");
            // `204` whether or not this device held it. A release is idempotent, and telling a caller
            // which case it was enumerates what other devices hold.
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => {
            tracing::warn!(%error, "could not release a print-agent binding");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "the store could not release the binding",
            )
                .into_response()
        }
    }
}
