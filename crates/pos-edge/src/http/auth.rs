// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Device authentication and staff sign-in on the domain routes
//! ([ADR-0084](../../../../docs/adr/0084-device-authentication.md)).
//!
//! Two gates guard the domain surface, in order:
//!
//! 1. [`require_paired_device`] — every request must present the bearer token a device was issued when
//!    it paired ([`crate::pairing`]). This is what closes "any host on the store LAN commands the
//!    edge": an unpaired tablet — or a laptop plugged into the store switch — is refused `401` before
//!    it reaches a handler. [`require_paired_device_ws`] is the same gate for `/ws`, which needs a
//!    second way to present the token because a browser cannot set a header on a WebSocket.
//! 2. [`require_signed_in`] — every *command* (and the store reads beside them) additionally requires a
//!    real employee signed in on that device. The command then runs under that person's
//!    [`Actor`], not a placeholder — so every sale, void and shift is attributable to who did it
//!    (S0b). The **session routes** below ([`sign_in`], [`sign_out`], [`current_session`]) sit
//!    behind the first gate but not the second: signing in is how a device passes the second gate,
//!    so it cannot itself require having passed it.
//!
//! Both gates run as middleware rather than per-handler extractors, so they guard the whole router in
//! one place — reads included: an unpaired or unsigned device has no more business reading the store's
//! tables than commanding them. On success the resolved [`DeviceId`] (first gate) and [`Actor`] (second
//! gate) ride in the request's extensions, and the command handlers read the `Actor`.
//!
//! # No secret in a log
//!
//! A PIN never enters a log, a span, or a response. A sign-in logs only the employee id (an identifier,
//! not PII) and the outcome — see [`crate::telemetry`].

use crate::store_lan::devices::{DeviceTransports, Transport};
use pos_edge_app::store::EdgeStore;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use pos_core::decision::Actor;
use pos_core::permission::{Permission, PermissionSet};
use pos_proto::ClockSource;
use pos_proto::devices::{DeviceClass, PublishedDevice, PublishedDevices};
use pos_proto::ids::DeviceId;
use pos_proto::money::Money;
use pos_proto::wire_enum::Open;

use crate::app::Edge;
use crate::auth::{Lockout, LockoutPolicy, Sessions, SignIn};
use crate::clock::SystemClock;
use crate::pairing::{DeviceToken, Pairing};
use crate::printing::{Printers, published_terminals};

/// The `tracing` target every event in this module carries.
///
/// Named rather than spelled out at the reader's end, so that
/// [`crate::telemetry::EXCLUDED_TARGETS`] — which keeps this module's per-employee sign-in,
/// wrong-PIN and lockout stream out of the durable log file (ADR-0117 decision 6) — cannot go stale
/// if the module moves.
pub(crate) const LOG_TARGET: &str = module_path!();

/// Refuses a request that does not carry a valid device token, and resolves the paired device for the
/// ones that do — placing its [`DeviceId`] in the request extensions for the next gate and the handler.
///
/// Absent, malformed, and unknown tokens all get the same `401`, so a probe learns nothing about which
/// of the three it hit.
pub(crate) async fn require_paired_device(
    State(pairing): State<Arc<Pairing>>,
    request: Request,
    next: Next,
) -> Response {
    gate(&pairing, bearer(&request), request, next).await
}

/// The same gate for `GET /ws`, which accepts the token from **either** the `Authorization` header or
/// the WebSocket subprotocol list.
///
/// # Why `/ws` needs a second channel
///
/// The store UI is a browser, and the browser `WebSocket` API cannot set request headers — there is
/// no way to send `Authorization` on an upgrade. So the token also travels in
/// `Sec-WebSocket-Protocol`, which the API *can* set (`new WebSocket(url, protocols)`).
///
/// The alternative was a query parameter, and it was rejected: the edge logs the request path on
/// every request ([`crate::telemetry`]), so `/ws?token=…` would write a device credential into the
/// log — against this module's own "no secret in a log" rule, and one careless log line away from
/// being permanent. A header is not logged.
///
/// `Authorization` is still accepted and tried first, because a non-browser consumer (the
/// third-party KDS the roadmap defers) can set it and should not have to learn this workaround.
pub(crate) async fn require_paired_device_ws(
    State(pairing): State<Arc<Pairing>>,
    request: Request,
    next: Next,
) -> Response {
    let presented = bearer(&request).or_else(|| subprotocol_token(&request));
    gate(&pairing, presented, request, next).await
}

/// Resolves `presented` against the issued tokens, or refuses. Shared by both gates so there is one
/// place that decides what a valid device token buys and what an invalid one is told.
async fn gate(
    pairing: &Pairing,
    presented: Option<DeviceToken>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(device_id) = presented.and_then(|token| pairing.device_for(&token)) else {
        return not_paired();
    };
    // Which transport the device came over, for the heartbeat's counts (ADR-0281).
    if let (Some(transport), Some(devices)) = (
        request.extensions().get::<Transport>().copied(),
        request.extensions().get::<Arc<DeviceTransports>>(),
    ) {
        devices.note(
            device_id,
            transport,
            SystemClock.now().as_milliseconds_since_epoch(),
        );
    }
    request.extensions_mut().insert(device_id);
    next.run(request).await
}

/// The `401` a caller whose token the edge does not accept is told: absent, malformed, unknown and
/// retired all read the same. One function, so the gates and the token probe
/// (`GET /api/pair/this_device`) cannot drift into telling a probe which of those it hit.
pub(crate) fn not_paired() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        "pair this device to reach the edge",
    )
        .into_response()
}

/// Refuses a request from a paired device that has no employee signed in, and resolves the signed-in
/// [`Actor`] for the ones that do — placing it in the request extensions for the handler (S0b).
///
/// Runs after [`require_paired_device`], so the [`DeviceId`] is already in the extensions; its absence
/// would be a router-wiring mistake, and this refuses safely rather than trusting an unauthenticated
/// request. A paired-but-unsigned device is refused **`403`**, distinct from the unpaired **`401`** the
/// first gate returns: the device's credential is valid, it just carries no authorised person yet, so
/// the UI shows the sign-in screen rather than sending the operator back to pair.
pub(crate) async fn require_signed_in(
    State(sessions): State<Arc<Sessions>>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(device_id) = request.extensions().get::<DeviceId>().copied() else {
        return not_paired();
    };
    // Checked and touched in one step, with the clock read inside it, so concurrent requests from
    // one device cannot see each other's instant as the clock going backwards (`Sessions::admit`).
    let Some(admission) = sessions.admit(device_id, || SystemClock.now()) else {
        // Nobody signed in, or the device has sat idle past the window (ADR-0091). The same `403`
        // either way, so the UI shows the sign-in screen without having to distinguish them.
        return (StatusCode::FORBIDDEN, "sign in to act on this device").into_response();
    };
    let employee_id = admission.employee_id;
    // The device is in use, so it is not idle. Memory always; the durable value is flushed only
    // when it has fallen a minute behind, so this gate does not put a write on every request.
    if admission.flush_due
        && let Err(error) = sessions.flush_last_seen(device_id, admission.now).await
    {
        // Not fatal: the in-memory instant has already moved, so the device keeps working and the
        // only cost is a slightly stale row if the box restarts in the next minute.
        tracing::warn!(error = %error, "could not flush a device's last-seen instant");
    }
    request.extensions_mut().insert(Actor {
        employee_id,
        device_id,
    });
    next.run(request).await
}

/// The device token from an `Authorization: Bearer <token>` header, if present and well-formed.
fn bearer(request: &Request) -> Option<DeviceToken> {
    request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .and_then(|token| DeviceToken::parse(token.trim()))
}

/// The device token offered as a WebSocket subprotocol, if one of the offered values is a token.
///
/// A client offers a list — `Sec-WebSocket-Protocol: pos-edge.v1, <token>` — and the server echoes
/// only the *name* ([`crate::http::ws::SUBPROTOCOL`]), never the token, so the credential does not
/// come back in the handshake response. Picking the entry out by shape is unambiguous:
/// [`DeviceToken::parse`] accepts exactly 32 lowercase hex characters, which no protocol name is.
fn subprotocol_token(request: &Request) -> Option<DeviceToken> {
    request
        .headers()
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .find_map(|offered| DeviceToken::parse(offered.trim()))
}

/// What the session routes ([`sign_in`], [`sign_out`], [`current_session`]) share: the [`Edge`]
/// whose synced roster a sign-in verifies against, the [`Sessions`] map it records the binding in,
/// and the [`Lockout`] that rate-limits PIN attempts. Cheap to clone — every field is an [`Arc`].
pub(crate) struct SignInDeps<S> {
    pub edge: Arc<Edge<S>>,
    pub sessions: Arc<Sessions>,
    pub lockout: Arc<Lockout>,
}

// A manual `Clone` (which axum's `State` requires) so it does not demand `S: Clone` the derive would.
impl<S> Clone for SignInDeps<S> {
    fn clone(&self) -> Self {
        Self {
            edge: Arc::clone(&self.edge),
            sessions: Arc::clone(&self.sessions),
            lockout: Arc::clone(&self.lockout),
        }
    }
}

/// A sign-in: the badge `code` a person types and their `pin`. Both are secrets and never logged.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SignInRequest {
    code: String,
    pin: String,
}

/// A successful sign-in: the employee the device now acts as.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SignedIn {
    pub(crate) employee_id: String,
}

/// A refused sign-in. `outcome` is `"wrong"` (bad code or PIN) or `"locked_out"`; `remaining` counts
/// attempts left before a lockout, and `locked_until_ms` says when a lockout lifts. Neither the code
/// nor whether it exists is revealed — a bad code and a bad PIN answer the same way.
#[derive(Debug, Serialize)]
pub(crate) struct SignInRefused {
    outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    remaining: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    locked_until_ms: Option<i64>,
}

/// The current sign-in on a device, for the UI to restore its state after a reload.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SessionState {
    signed_in: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    employee_id: Option<String>,
    /// Whether a replacement machine has taken this store — `active`, `superseded` or `invalid`
    /// ([ADR-0123](../../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)).
    ///
    /// On this route rather than a new one because it is the call the app already makes before it
    /// draws anything, and because the state is a fact about the *box*, not about who is signed in:
    /// a superseded till should say so on its sign-in screen, before anybody tries to seat a table.
    lease_standing: &'static str,
    /// Whether anyone can sign in on this box: at least one published member of staff has a PIN
    /// ([`StaffRoster::sign_in_ready`](crate::app::StaffRoster::sign_in_ready)).
    ///
    /// It says nothing about any one badge code. It lets the sign-in screen tell a store the
    /// console has not staffed yet from a mistyped PIN; the refusal alone answers both the same.
    sign_in_ready: bool,
    /// Whether the store decides with each person's own set
    /// ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)
    /// decision 6). `false`: every control works as before, and the two lists below are what the
    /// person's roles say, not what the store enforces.
    permissions_enforced: bool,
    /// The permission ids the signed-in person holds directly, sorted. Empty when nobody is signed
    /// in. The till hides what is in neither list once the store enforces them; the edge stays the
    /// authority and refuses it anyway.
    permissions: Vec<&'static str>,
    /// The permission ids the signed-in person holds only with approval, sorted: the till asks for
    /// an approver before sending the act.
    permissions_with_approval: Vec<&'static str>,
    /// The ids of the roles the signed-in person holds, sorted, from the roster the sign-in was
    /// authorised against; empty when nobody is signed in or the person holds none. The till
    /// chooses a package's role variants and a role's home with them
    /// ([ADR-0213](../../../../docs/adr/0213-a-store-knows-each-persons-roles.md) decision 2).
    /// They grant nothing, and are never logged.
    role_ids: Vec<String>,
    /// The most a bill's discounts may come to before the next one needs a manager, for the
    /// signed-in person, in the store's currency: the figure the edge compares with a bill's
    /// discounts plus the next one
    /// ([ADR-0313](../../../../docs/adr/0313-the-till-shows-a-person-their-own-discount-ceiling.md),
    /// [ADR-0325](../../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md)).
    /// The headroom on a bill is this less the bill's `manual_discount_total`.
    /// A person whose roles configure none is sent zero, because zero is what the edge enforces.
    /// Absent when nobody is signed in. About the person reading it; never logged.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    discount_ceiling: Option<Money>,
    /// How many seconds an attended till may sit untouched before it signs its person out and
    /// locks, from the store's `session` node
    /// ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md));
    /// `0` never locks. A fact about the store rather than the person, so it is sent whoever is
    /// signed in. The till keeps the time, because what counts as a touch is what happens on its
    /// screen.
    idle_lock_seconds: u32,
    /// How many seconds an untouched kiosk order waits before the kiosk voids it, from the store's
    /// `kiosk` node ([ADR-0224](../../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md)
    /// decision 5). A store fact like the idle lock; only a kiosk's till reads it.
    kiosk_abandon_seconds: u32,
    /// How many seconds the store gives its card terminal to answer, from its `billing` node
    /// ([ADR-0353](../../../../docs/adr/0353-a-card-attempt-is-recorded-before-the-terminal-is-asked-and-holds-its-bill.md)
    /// decision 4). A till and a kiosk wait for a card a little longer than this, and no longer.
    card_answer_wait_seconds: i64,
    /// The float the Shift screen fills in when a shift opens, in the store currency's minor unit,
    /// from the store's `shift` node (ADR-0160 decision 2); `0` fills in nothing. A store fact like
    /// the idle lock, sent whoever is signed in. The cashier may change it, and the shift opens with
    /// what they send.
    opening_float_minor: i64,
    /// The store's display language (a BCP 47 tag from the `locale` node), absent when it sets
    /// none — the one `locale` fact sent before sign-in. `GET /api/locale` answers only a signed-in
    /// person, so without it a device that has never signed in draws its sign-in screen in English
    /// on a Vietnamese store (pilot run 2, N8). A fact about the store, not the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    display_language: Option<String>,
    /// The class of device this one is, where the store's `devices` node names one on the
    /// `TERMINAL` entry the device is bound to through its print-agent binding
    /// ([ADR-0201](../../../../docs/adr/0201-the-till-runs-on-every-device-class.md) decision 3,
    /// [ADR-0112](../../../../docs/adr/0112-print-agents.md)). Absent means "read it from the
    /// screen": no terminal names a class, this device is bound to none, or the binding could not
    /// be read. A fact about the device, sent whoever is signed in; the till chooses a package
    /// screen's variant by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    device_class: Option<Open<DeviceClass>>,
}

/// The class the `TERMINAL` entry `device` is bound to names, if any. The binding is read only
/// when some terminal in the node names a class, so a store that names none reads nothing more
/// than before; one that cannot be read is logged and answered as none, so the till reads its
/// screen rather than guess.
async fn device_class_of(
    devices: &PublishedDevices,
    printers: Option<&Arc<Printers>>,
    device: DeviceId,
) -> Option<DeviceClass> {
    if !published_terminals(devices).any(|entry| entry.device_class().is_some()) {
        return None;
    }
    let terminal = match printers?.terminal_of(device).await {
        Ok(terminal) => terminal?,
        Err(error) => {
            tracing::warn!(target: "pos_edge::http::auth", %device, %error, "the terminal a device is bound to could not be read");
            return None;
        }
    };
    published_terminals(devices)
        .find(|entry| entry.device_id == terminal)
        .and_then(PublishedDevice::device_class)
}

/// The ids of the permissions in `set`, sorted, as the session read reports them.
fn permission_ids(set: PermissionSet) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = Permission::ALL
        .iter()
        .copied()
        .filter(|permission| set.contains(*permission))
        .map(|permission| permission.meta().id)
        .collect();
    ids.sort_unstable();
    ids
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/session/sign-in",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("signing in, gated by the badge code and PIN"))),
    request_body(
        content = SignInRequest, description = "`code`, the badge code a person types, and `pin`. Both are secrets and are never logged",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = SignedIn, description = "Signed in: the body carries the `employee_id` the device now acts as"),
        (status = 401, description = "Refused: `outcome` is `wrong` or `locked_out`, with `remaining` attempts or \
                                      `locked_until_ms`. A wrong code and a wrong PIN answer the same; an unpaired \
                                      device also gets 401"),
        (status = 503, description = "The sign-in could not be recorded, or, on a store with a kiosk terminal, \
                                      whether this device is a kiosk cannot be read"),
    ),
    tag = "session",
))]
/// `POST /api/session/sign-in` — verify a badge code + PIN against the synced roster and, on success,
/// bind the signed-in employee to this device (S0b/ADR-0084).
pub(crate) async fn sign_in<S>(
    State(deps): State<SignInDeps<S>>,
    Extension(device_id): Extension<DeviceId>,
    printers: Option<Extension<Arc<Printers>>>,
    Json(request): Json<SignInRequest>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let now = SystemClock.now();
    let session = deps.edge.session();
    // An unknown code, a member with no id, or one with no PIN set: refuse the same way a wrong PIN is
    // refused, and without running the lockout (there is no employee to key it on), so a probe cannot
    // tell an existing code from a missing one.
    let Some((employee_id, phc)) = session.staff.credentials(&request.code) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(SignInRefused {
                outcome: "wrong",
                remaining: None,
                locked_until_ms: None,
            }),
        )
            .into_response();
    };
    // The store's own lockout numbers (ADR-0160), read from the session this attempt runs on.
    let policy = LockoutPolicy::of(&session.session_settings);
    match deps
        .lockout
        .authenticate(employee_id, phc, &request.pin, now, policy)
    {
        SignIn::Ok => {
            // On a kiosk, a person signing in is leaving it, which needs `admin.kiosk.exit`
            // (ADR-0224 decision 4); the kiosk stays signed in as itself otherwise.
            let printers = printers.as_ref().map(|Extension(printers)| printers);
            if let Some(refused) =
                super::kiosk::refuse_kiosk_exit(&deps, printers, device_id, employee_id).await
            {
                return refused;
            }
            // Recorded durably before it is reported (ADR-0091): telling someone they are signed in
            // and then silently forgetting would surface mid-sale.
            if let Err(error) = deps.sessions.sign_in(device_id, employee_id, now).await {
                tracing::error!(error = %error, %device_id, "could not record a sign-in");
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "could not record the sign-in",
                )
                    .into_response();
            }
            // Which person signs in or mistypes is never logged, here or below: kept, it would be an
            // attendance record (ADR-0117 decision 6), and journald keeps what standard output says.
            tracing::info!(%device_id, "staff signed in");
            (
                StatusCode::OK,
                Json(SignedIn {
                    employee_id: employee_id.to_string(),
                }),
            )
                .into_response()
        }
        SignIn::Wrong { remaining } => {
            tracing::warn!(%device_id, remaining, "staff sign-in refused: wrong pin");
            (
                StatusCode::UNAUTHORIZED,
                Json(SignInRefused {
                    outcome: "wrong",
                    remaining: Some(remaining),
                    locked_until_ms: None,
                }),
            )
                .into_response()
        }
        SignIn::LockedOut { until_ms } => {
            tracing::warn!(%device_id, "staff sign-in refused: locked out");
            (
                StatusCode::UNAUTHORIZED,
                Json(SignInRefused {
                    outcome: "locked_out",
                    remaining: None,
                    locked_until_ms: Some(until_ms),
                }),
            )
                .into_response()
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/session/sign-out",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("signing out of one's own session"))),
    responses(
        (status = 204, description = "Signed out, or nobody was signed in"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
    ),
    tag = "session",
))]
/// `POST /api/session/sign-out` — clear the sign-in on this device (end of shift, or handing the tablet
/// on). Idempotent: signing out a device nobody is signed in on still returns `204`.
pub(crate) async fn sign_out<S>(
    State(deps): State<SignInDeps<S>>,
    Extension(device_id): Extension<DeviceId>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    // Memory is cleared first and unconditionally (see `Sessions::sign_out`), so a registry that
    // cannot be written still leaves the device signed *out* on this box. Reporting the failure
    // matters — the durable row will still say signed-in after a restart — but refusing the
    // sign-out would be worse: the operator would believe the till is locked when it is not.
    if let Err(error) = deps.sessions.sign_out(device_id).await {
        tracing::error!(error = %error, "signed out locally but could not clear the durable record");
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/session",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("who is signed in on this device"))),
    responses(
        (status = 200, body = SessionState, description = "Whether anyone is signed in on this device and who; the box's lease \
                                      standing; whether anyone can sign in; the person's permissions, held \
                                      directly and with approval, and their discount ceiling; the till's idle lock; the opening float; the store's display language; and this device's class, where its till names one"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
    ),
    tag = "session",
))]
/// `GET /api/session` — who is signed in on this (paired) device, so the UI resumes on the right screen
/// after a reload without re-typing a PIN.
pub(crate) async fn current_session<S>(
    State(deps): State<SignInDeps<S>>,
    Extension(device_id): Extension<DeviceId>,
    printers: Option<Extension<Arc<Printers>>>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    // The box's own standing rides the body as well as the `pos-lease-standing` header
    // (ADR-0123), so the state is answerable with `curl` and not only by a browser reading response
    // headers — and so the app has it on the one call it makes before drawing anything.
    let lease_standing = deps.edge.lease().token();
    let session = deps.edge.session();
    let sign_in_ready = session.staff.sign_in_ready();
    let permissions_enforced = session.permissions_enforced;
    let idle_lock_seconds = session.session_settings.idle_lock_seconds();
    let kiosk_abandon_seconds = session.kiosk.abandon_seconds();
    let card_answer_wait_seconds = session.billing.card_answer_wait_seconds();
    let opening_float_minor = session.shift.opening_float_minor();
    let display_language = session.display_language.clone();
    let device_class = device_class_of(&session.devices, printers.as_deref(), device_id)
        .await
        .map(Open::from_known);
    let state = match deps.sessions.employee_now(device_id, || SystemClock.now()) {
        Some(employee_id) => SessionState {
            signed_in: true,
            employee_id: Some(employee_id.to_string()),
            lease_standing,
            sign_in_ready,
            permissions_enforced,
            permissions: permission_ids(
                session
                    .staff
                    .permissions_for(employee_id)
                    .unwrap_or(PermissionSet::EMPTY),
            ),
            permissions_with_approval: permission_ids(
                session.staff.permissions_with_approval_for(employee_id),
            ),
            role_ids: session
                .staff
                .role_ids_for(employee_id)
                .iter()
                .map(ToString::to_string)
                .collect(),
            discount_ceiling: Some(
                session
                    .staff
                    .discount_ceiling_for(employee_id)
                    .unwrap_or_else(|| Money::zero(session.currency)),
            ),
            idle_lock_seconds,
            kiosk_abandon_seconds,
            card_answer_wait_seconds,
            opening_float_minor,
            display_language,
            device_class,
        },
        None => SessionState {
            signed_in: false,
            employee_id: None,
            lease_standing,
            sign_in_ready,
            permissions_enforced,
            permissions: Vec::new(),
            permissions_with_approval: Vec::new(),
            role_ids: Vec::new(),
            discount_ceiling: None,
            idle_lock_seconds,
            kiosk_abandon_seconds,
            card_answer_wait_seconds,
            opening_float_minor,
            display_language,
            device_class,
        },
    };
    Json(state).into_response()
}
