// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The axum router.
//!
//! Two routers compose the surface ([ADR-0018](../../../../docs/adr/0018-http-websocket-stack.md)): an
//! infrastructure [`router`] over [`AppState`] (health, the WebSocket fan-out, pairing, and the
//! embedded UI), and a [`domain_router`] over the application [`Edge`] carrying the floor, order,
//! bill and shift routes. Each domain route is a thin shell: parse the path, call the synchronous
//! `pos_core` decision the [`crate::app`] loop applies inside one transaction, and map the outcome
//! to a status — a refused command is the caller's fault (`409`), an unreachable store is `503`.
//!
//! The infra router is *mostly* unauthenticated by necessity — a health probe, and the pairing
//! exchange a device needs before it has any credential — with `/ws` the exception: it carries the
//! paired-device gate, because what it streams is the store's committed event log.

pub mod assets;
pub mod auth;
pub mod bills;
mod card;
mod cash_movements;
pub mod check;
mod comp;
mod correction_request;
mod counter;
mod custom_data;
mod finish_writes;
pub mod floor;
pub mod gateway;
mod guarded;
pub mod health;
mod integrations;
pub mod kds;
mod kiosk;
mod kiosk_lock;
mod kiosk_scope;
pub mod layout;
pub mod lines;
mod live;
pub mod locale;
pub mod menu;
#[cfg(feature = "openapi")]
mod openapi;
#[cfg(all(test, feature = "openapi"))]
mod openapi_required;
pub mod package;
pub mod pair;
pub mod pair_ca;
mod payments;
mod print_agent;
mod print_jobs;
mod printers;
pub mod qr;
pub mod reason_codes;
mod recipient;
mod region_errors;
mod reports;
mod reprice;
mod request_keys;
mod retax;
mod revalidate;
pub mod route_permissions;
mod scan;
mod shift_x;
pub mod shifts;
mod sync;
pub mod tables;
mod tabs;
mod void_settled;
mod weigh;
mod wording;
pub mod ws;

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{NotForContentType, Predicate as _, SizeAbove};
use tower_http::trace::TraceLayer;

use pos_core::error::DomainError;
use pos_core::weighing::WeighError;
use pos_ports::subject_store::SubjectStore;
use pos_proto::ulid::Ulid;

pub use self::finish_writes::{STOP_WAITS, finish_writes, writes_finished};
pub use self::request_keys::{IDEMPOTENCY_KEY_HEADER, IDEMPOTENCY_REPLAYED_HEADER};
use self::revalidate::revalidated;
use crate::app::{AppError, Edge};
use crate::auth::Sessions;
use crate::lease_state::CurrentStanding;
use crate::pairing::Pairing;
use crate::state::AppState;
use pos_edge_app::store::EdgeStore;

/// The header every `/api/*` response carries: the edge's release version
/// ([ADR-0111](../../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)).
///
/// Named here rather than in [`crate::version`] because it is an HTTP concern; `crate::origins`
/// reads it too, to expose it across an origin.
pub(crate) const EDGE_VERSION_HEADER: HeaderName = HeaderName::from_static("pos-edge-version");

/// The header every `/api/*` response carries beside the version: whether a replacement machine
/// has taken this store
/// ([ADR-0123](../../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)).
///
/// One of `active`, `superseded` or `invalid`. `crate::origins` exposes it across an origin for the
/// same reason it exposes the version: a cross-origin page cannot read a header nobody listed.
pub(crate) const LEASE_STANDING_HEADER: HeaderName = HeaderName::from_static("pos-lease-standing");

/// The header a refused or failed domain command carries beside its plain-text reason: a stable,
/// `UPPER_SNAKE_CASE` token naming *which* refusal it was
/// ([ADR-0137](../../../../docs/adr/0137-a-deep-outbox-warns-and-never-refuses.md)).
///
/// The body stays the English sentence it always was, so nothing that reads it changes. The token is
/// what a till translates: an operator working in Vietnamese was shown *"the store is unavailable"*
/// or *"the command was refused: …"* verbatim, with no next step, because the only thing the screen
/// had to go on was a sentence written for a log. The vocabulary is AIP-193's `reason` — the
/// machine-readable half of an error — carried in a header because the edge's error bodies predate
/// the JSON shape and changing them would break every caller that shows them.
pub(crate) const ERROR_REASON_HEADER: HeaderName = HeaderName::from_static("pos-error-reason");

/// The header a `PERMISSION_DENIED` refusal carries beside its reason: the id of the permission the
/// person lacks, such as `sales.line.void`
/// ([ADR-0294](../../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
/// decision 4).
pub(crate) const MISSING_PERMISSION_HEADER: HeaderName =
    HeaderName::from_static("pos-missing-permission");

/// Beside [`MISSING_PERMISSION_HEADER`]: its label's translation key, `permission.<id>`, which the
/// till shows ("You need: <label>") rather than the raw id.
pub(crate) const MISSING_PERMISSION_LABEL_KEY_HEADER: HeaderName =
    HeaderName::from_static("pos-missing-permission-label-key");

/// Stamps [`EDGE_VERSION_HEADER`] on every `/api/*` response.
///
/// # Why a response header, and why on the whole application
///
/// Version drift between an app and the edge it talks to shows up *after* pairing — an OTA ring
/// moves the edge on a Tuesday, or a shell updates itself overnight — so a value read once at
/// pairing time is a value that was true once. A response header rides the answer the app already
/// asked for, and arrives on the call that just failed rather than on a poll the app had to guess
/// the timing of.
///
/// Applied to the merged application and gated on the path, rather than per sub-router the way the
/// CORS layer is. The two are not the same kind of decision: CORS coverage is a *policy* about which
/// routes another origin may address, so a route is covered because a constructor named it. This is
/// a fact about the binary, true of every `/api` answer it gives — **including the `200 text/html`
/// the asset fallback returns for a path one side moved**, which is precisely the failure the header
/// exists to explain and which no `/api` sub-router would ever see.
async fn stamp_edge_version(
    State(standing): State<Arc<CurrentStanding>>,
    request: Request,
    next: Next,
) -> Response {
    let is_api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    if !is_api {
        return response;
    }
    if let Ok(value) = HeaderValue::from_str(crate::version::VERSION) {
        response.headers_mut().insert(EDGE_VERSION_HEADER, value);
    }
    // And the box's standing, on the same answer and for the same reason the version rides here
    // (ADR-0123): a supersession happens *during* service, so a value the app read once at pairing
    // time is a value that was true once. `from_static` on a token this enum can only produce, so
    // the fallible construction the version needs is not needed here.
    response.headers_mut().insert(
        LEASE_STANDING_HEADER,
        HeaderValue::from_static(standing.token()),
    );
    response
}

/// Builds the router over the shared [`AppState`].
///
/// Kept separate from binding a socket so a test can drive it with
/// [`tower::ServiceExt::oneshot`](https://docs.rs/tower/latest/tower/trait.ServiceExt.html) and never
/// touch the network — the same reason the logic lives in the library, not in `main`.
pub fn router(state: AppState) -> Router {
    // One WebSocket per device, fed by the fan-out (ADR-0018) — behind the paired-device gate
    // (roadmap-v3 S0c). It is a sub-router precisely so the gate covers `/ws` and nothing else here:
    // `/healthz` must answer an unauthenticated probe, `/api/pair` is how a device *gets* a token,
    // and the asset fallback serves the app that does the pairing.
    //
    // Before S0c this route sat on the ungated router and streamed every committed event — orders,
    // bills, settlements — to any host that could route to the box. ADR-0084 deferred the fix to
    // B6.1; the 2026-09-02 tree audit ruled it a live hole rather than a deferral. The read-only
    // *scope* and the per-event-type filter still belong to B6.1.
    let live = Router::new()
        .route("/ws", get(ws::fan_out))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state.pairing),
            auth::require_paired_device_ws,
        ))
        // Outermost, so a cross-origin upgrade is refused before the token is even looked at. `/ws`
        // carries its own origin check rather than the CORS layer the `/api` routes carry, because a
        // browser applies no same-origin policy to a WebSocket handshake at all — the layer would be
        // decoration on this route (ADR-0111, and see `require_permitted_origin_ws`).
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state.origins),
            crate::origins::require_permitted_origin_ws,
        ))
        .with_state(state.clone());

    // One policy value, applied to the covered subsets and to nothing else (ADR-0111). Layering it
    // on the merged application would be the single point that reaches every covered route — and
    // would also cover `/healthz`, `/ws`, the asset fallback and `POST /api/activate`, every one of
    // which that record declares *not* covered. A route is covered because a constructor named it.
    let cors = crate::origins::cors_layer(&state.origins);

    // Redeem a pairing code for a device token (ADR-0030). The human-facing `/pair?code=` URL is a
    // GET that falls through to the single-page app, which posts the code here.
    //
    // Its own sub-router, and not a `.route(…).layer(cors)` on the merged one, because
    // `Router::layer` covers every route added *before* it — which would silently pull in `/healthz`
    // and `/ws`, both of which ADR-0111 declares not covered. A sub-router makes the coverage the
    // shape the record describes instead of an artefact of statement order.
    let pair = Router::new()
        .route("/api/pair", post(pair::pair))
        .layer(cors.clone())
        .with_state(state.clone());

    let state_for_devices = state.clone();
    Router::new()
        .route("/healthz", get(health::healthz))
        .merge(live)
        .merge(pair)
        // POS Station's "is my token still accepted" probe, and which devices are paired (ADR-0091),
        // behind the paired-device gate alone. Station asks with nobody signed in, and behind the
        // signed-in gate every such probe would answer `403`, so the app could no longer tell a live
        // pairing from a lost one. The probe answers for the calling token alone; the list stays
        // here while a Station older than the probe still reads it instead (ADR-0158 decision 8).
        // Retiring a device is a manager's act, on the domain router.
        .merge(
            Router::new()
                .route("/api/pair/this_device", get(pair::this_device))
                .route("/api/pair/devices", get(pair::paired_devices))
                .layer(axum::middleware::from_fn_with_state(
                    Arc::clone(&state_for_devices.pairing),
                    auth::require_paired_device,
                ))
                // Outside the paired gate: a preflight carries no `Authorization` by specification,
                // so a layer applied inside would answer every preflight `401` — and that failure
                // reads to an operator as "pairing is broken", the worst possible mislabelling of a
                // routing mistake.
                .layer(cors)
                .with_state(state_for_devices),
        )
        // Anything not matched is a UI asset; an unknown path falls back to index.html so a
        // client-routed path (the P6 single-page app) still loads.
        .fallback(assets::serve)
        // Records a span per request; it logs the method, path and status — never a request body,
        // which is where PII would be (see `crate::telemetry`).
        //
        // The span is built by hand rather than taken from `DefaultMakeSpan`, which records the
        // whole **URI**. That comment above was aspirational until ADR-0117: the URI carries the
        // query string, `/pair?code=NNNNNN` is a route this server serves, and a durable log makes
        // the difference between a path and a URI the difference between a spent credential and a
        // live one. `uri().path()` is what the sentence always claimed.
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
                tracing::info_span!(
                    "request",
                    method = %request.method(),
                    path = request.uri().path(),
                )
            }),
        )
        .with_state(state)
}

/// How long a request may take before the edge gives up on it.
///
/// Generous on purpose. Nothing a till asks for is slow — the domain routes are SQLite reads and
/// appends on the same machine — with one exception: verifying a PIN runs Argon2, which is
/// deliberately expensive and is the one legitimate request that can take a noticeable fraction of a
/// second on the cheap hardware a store actually buys. A budget tight enough to be interesting would
/// have to be tight enough to refuse a sign-in on a busy box, which trades a real outage for a
/// theoretical one.
///
/// So this is not a performance target. It is the line past which a request is no longer a request:
/// a connection that declared a body and never sent it, a handler that will not return. A minute
/// costs a genuine slow caller nothing and turns an indefinite hold into an answer and a log line.
///
/// # Why a minute and not thirty seconds
///
/// One route on this edge legitimately waits on the internet: `POST /api/activate` makes a cloud
/// round trip inside the request, and `server::ACTIVATION_TIMEOUT` gives that trip **thirty
/// seconds** before it fails on its own terms. A deadline set to the same figure would race it, and
/// on a slow link the race would usually be won here — turning "activation was slow and worked" into
/// `408`, on the one-shot step that brings a new store online, where a confusing failure costs an
/// engineer a site visit.
///
/// The relationship is asserted at compile time beside that constant rather than written down here
/// and remembered, because the two are a pair and the next person to tune either will be looking at
/// only one of them.
///
/// A constant rather than a setting, because no store has a reason to differ and a knob nobody turns
/// is a knob that goes wrong (`docs/design-principles.md`). If one ever does, it becomes a published
/// value then.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// Gives every request a deadline.
///
/// Applied by the caller to the **fully merged** application, for the reason [`stamp_version`] is:
/// [`Router::layer`] wraps only what is registered when it is called, and the forty domain routes
/// are merged afterwards. Those are the routes a till sells through, and a timeout that covered the
/// three pairing routes and the asset fallback alone would be decoration.
///
/// Measured before it existed: a connection that sent `Content-Length: 40` and then nothing held a
/// socket and a task **indefinitely** — the probe gave up after five seconds rather than the server
/// doing so. With this, the same connection is answered `408 Request Timeout` at the budget. That is
/// the whole of what it is for: a store's till has no business holding a connection open forever for
/// anyone, least of all on a shop network a guest's phone can reach ([ADR-0111](../../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)).
///
/// **It does not touch the fan-out.** A `/ws` upgrade produces its `101` at once and the socket
/// lives on outside the request this layer is timing, so a kitchen display connected all service is
/// unaffected — asserted in `tests/request_timeout.rs` rather than reasoned about, because a layer
/// that quietly severed every display at thirty seconds would be a far worse bug than the one this
/// fixes.
///
/// **A card has a limit of its own** ([`CARD_GRACE`]): `card_wait` is what the store gives its terminal,
/// read for each request, so a newly published value is followed at once.
pub fn time_out<W>(app: Router, card_wait: W) -> Router
where
    W: Fn() -> Duration + Clone + Send + Sync + 'static,
{
    time_out_for(app, REQUEST_TIMEOUT, card_wait)
}

/// How much longer than the store gives its terminal (`billing.card_answer_wait_seconds`) the request
/// that takes a card may last, so the store's own answer, that the result is not known, comes before the
/// deadline. The till waits 5 s more again (`ui/src/api/client.ts`).
pub const CARD_GRACE: Duration = Duration::from_secs(10);

/// [`time_out`] with the budget named, for a test that cannot wait a minute to watch a deadline pass.
///
/// Separate so the suite exercises *this* function rather than building its own layer. The shipped
/// call is [`time_out`] and there is deliberately no way to configure the budget from outside the
/// binary — see [`REQUEST_TIMEOUT`].
pub fn time_out_for<W>(app: Router, budget: Duration, card_wait: W) -> Router
where
    W: Fn() -> Duration + Clone + Send + Sync + 'static,
{
    app.layer(axum::middleware::from_fn(
        move |request: Request, next: Next| {
            let limit = if takes_a_card(request.method(), request.uri().path()) {
                card_wait().saturating_add(CARD_GRACE)
            } else {
                budget
            };
            async move {
                // `408`: what a request that outran its own deadline is, and what a proxy or a client
                // library knows how to retry.
                tokio::time::timeout(limit, next.run(request))
                    .await
                    .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response())
            }
        },
    ))
}

/// How long the store gives its card terminal to answer, as its `billing` node says it now.
pub fn card_wait_of<S: Send + Sync + 'static>(
    edge: &Arc<Edge<S>>,
) -> impl Fn() -> Duration + Clone + Send + Sync + 'static {
    let edge = Arc::clone(edge);
    move || {
        let seconds = edge.session().billing.card_answer_wait_seconds();
        Duration::from_secs(u64::try_from(seconds).unwrap_or(0))
    }
}

/// Whether this is `POST /api/bills/{id}/card`, the one request that waits for a guest at the terminal.
/// Resolving a parked card asks the acquirer and nobody, so it keeps the general limit.
fn takes_a_card(method: &axum::http::Method, path: &str) -> bool {
    method == axum::http::Method::POST
        && path
            .strip_prefix("/api/bills/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, rest)| rest == "card")
}

/// The smallest body worth compressing, in bytes. Below this a refusal or a one-line answer gains
/// nothing a gzip header and a deflate stream do not cost back.
pub const COMPRESS_ABOVE: u64 = 1024;

/// Gzips a response for a client that asks, when it is large enough to be worth it
/// ([ADR-0138](../../../../docs/adr/0138-the-edge-compresses-what-it-sends.md)).
///
/// The menu, the floor and the live orders are re-read on every reload, wake and `resync`, and on
/// a large store they are about half a megabyte a time uncompressed, over the shop's own Wi-Fi. gzip
/// takes them down by roughly 90%.
///
/// Negotiated: a client that sends no `Accept-Encoding: gzip` — a print agent, a `curl` in a runbook
/// — gets exactly the bytes it got before. A `/ws` upgrade is a `101` with no body, so the size floor
/// never lets it through; images and event streams are excluded by content type. Applied by the
/// caller to the fully merged application, for the reason [`stamp_version`] is.
pub fn compress(app: Router) -> Router {
    app.layer(
        CompressionLayer::new().compress_when(
            SizeAbove::new(COMPRESS_ABOVE)
                .and(NotForContentType::GRPC)
                .and(NotForContentType::IMAGES)
                .and(NotForContentType::SSE),
        ),
    )
}

/// Stamps the release and the lease standing onto every `/api/*` answer this application gives.
///
/// Applied by the caller, to the **fully merged** application, and that is not a style preference.
/// [`Router::layer`] wraps only the routes registered at the moment it is called; a sub-router
/// merged in afterwards is not covered. Applied inside [`router`], as it was, it reached the three
/// pairing routes and the asset fallback and left the forty domain routes and the two activation
/// routes bare — which is every route a till actually sells through.
///
/// That made both banners the header feeds read as "nothing to say". The version-drift banner
/// ([ADR-0111](../../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)) and the superseded
/// banner ([ADR-0123](../../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)) are both
/// fail-silent by design: a missing header leaves the previous value, so absence is indistinguishable
/// from agreement. A gap here is quiet rather than loud, which is why it needs saying out loud.
///
/// Outermost, so it also stamps a response a layer below refused — the call that just failed is
/// exactly the one an operator is looking at when they ask what this box is running.
pub fn stamp_version(app: Router, standing: Arc<CurrentStanding>) -> Router {
    app.layer(axum::middleware::from_fn_with_state(
        standing,
        stamp_edge_version,
    ))
}

/// Builds the domain routes over the application [`Edge`].
///
/// Generic over the store `S`, so the identical routes run against `pos-fakes` and `store-sqlite`
/// (ADR-0013). Merged with [`router`] at composition.
///
/// Two auth gates guard the surface (ADR-0084), and the router is split so each carries the right
/// one:
/// - **Guarded** — the floor, order, bill, shift and KDS routes — needs a paired device *and* an
///   employee signed in on it, so every read and command runs under a real
///   [`Actor`](pos_core::decision::Actor). It carries both middlewares.
/// - **Session** — sign-in, sign-out, and "who is signed in" — needs a paired device but *not* a
///   sign-in (signing in is how a device passes the second gate). It carries only the first.
///
/// The signed-in bindings ([`Sessions`]) are supplied by the caller, because `serve` builds a
/// *durable* one over the store's device registry and loads it before the first request arrives
/// (ADR-0091) — so a restart no longer makes every member of staff re-enter a PIN. A caller with no
/// registry (a test, the on-fakes example) passes `Arc::new(Sessions::new())` and gets the
/// in-memory lifetime this had before S0d. The PIN lockout
/// ([`Lockout`](crate::auth::Lockout)) is the edge's own ([`Edge::pin_lockout`]), because a
/// manager's approval PIN counts against the same person the sign-in screen counts. It stays in
/// memory, since it is a rate limiter and a restart clearing it is the safe direction (it forgets
/// failures, never successes).
pub fn domain_router<S, Q, A, J, W>(
    edge: Arc<Edge<S>>,
    queue: Q,
    agents: A,
    jobs: J,
    wake: W,
    pairing: Arc<Pairing>,
    sessions: Arc<Sessions>,
    origins: &Arc<crate::origins::Origins>,
) -> Router
where
    S: EdgeStore + SubjectStore + Send + Sync + 'static,
    Q: crate::queue::QueueNumberAuthority + 'static,
    A: crate::print_agent::PrintAgents + Clone + 'static,
    J: crate::print_queue::PrintQueue + 'static,
    W: crate::print_wake::PrintWake + 'static,
{
    // Guarded: a paired, signed-in device. The signed-in gate is layered here (inner); the paired
    // gate is layered on the merged router below (outer), so it runs first and leaves the `DeviceId`
    // the signed-in gate reads.
    let guarded = signed_in(
        keyed(guarded::guarded_routes::<S>(), &edge),
        Arc::clone(&sessions),
        scope_of(&edge),
    )
    .with_state(Arc::clone(&edge));
    let counter = counter_routes(Arc::clone(&edge), queue, Arc::clone(&sessions));
    let binding = binding_routes(Arc::clone(&edge), agents.clone(), Arc::clone(&sessions));
    let codes = code_routes(
        Arc::clone(&edge),
        Arc::clone(&pairing),
        Arc::clone(&sessions),
    );
    // And the agent's own two routes, which carry the paired gate **and no second one**: an agent is
    // an unattended process, so requiring a sign-in would mean a manager's PIN before every kitchen
    // ticket (ADR-0112). They join the five paired-only routes the edge already serves rather than
    // inventing a sixth kind of gate. The binding is what says which terminal the caller answers
    // for; nothing in the request gets to claim it.
    let jobs = print_jobs::router(Arc::clone(&edge), agents, jobs, wake);
    // HQ's wording, behind the paired gate only: the sign-in screens are worded too (ADR-0273).
    let wording = Router::new()
        .route("/api/wording", revalidated(get(wording::till_wording::<S>)))
        .with_state(Arc::clone(&edge));
    let session = session_routes(edge, sessions);

    // Every domain route requires a paired device (ADR-0084). The check runs once here, over the
    // pairing state, so it guards reads, writes and the session routes alike before any handler; the
    // middleware carries its own `Arc<Pairing>` state, independent of the routes' own state.
    guarded
        .merge(session)
        .merge(wording)
        .merge(counter)
        .merge(binding)
        .merge(codes)
        .merge(jobs)
        // Paired gate only: a region can fail on the sign-in screen (ADR-0335).
        .merge(region_errors::router())
        .layer(axum::middleware::from_fn_with_state(
            pairing,
            auth::require_paired_device,
        ))
        // Each kiosk device's network address, as first seen, which the kiosk sign-in, the kiosk
        // gate and a new binding read (ADR-0283 decision 2, finding K2).
        .layer(axum::Extension(Arc::new(kiosk_lock::KioskLock::default())))
        // Applied last, so it is *outermost* over all twenty-two domain routes and over the paired
        // gate. A preflight carries no `Authorization` by specification, so a CORS layer applied
        // inside the gate would answer every preflight `401` and every cross-origin call would fail
        // — reading to an operator as "pairing is broken" (ADR-0111).
        .layer(crate::origins::cors_layer(origins))
}

/// Honours a request's key on `router`'s routes (ADR-0354): the acts a person starts. Not on pairing,
/// sign-in or the print agent, whose answers carry a credential or a job.
fn keyed<T, S>(router: Router<T>, edge: &Arc<Edge<S>>) -> Router<T>
where
    T: Clone + Send + Sync + 'static,
    S: EdgeStore + Send + Sync + 'static,
{
    router.layer(axum::middleware::from_fn_with_state(
        Arc::clone(edge),
        request_keys::honour_key::<S>,
    ))
}

/// The signed-in gate over `router`: a person signed in on the paired device, and inside it the
/// kiosk's (ADR-0224), which keeps a kiosk's own record to self-order's routes and its own orders.
fn signed_in<T>(
    router: Router<T>,
    sessions: Arc<Sessions>,
    scope: Arc<dyn kiosk_scope::KioskScope>,
) -> Router<T>
where
    T: Clone + Send + Sync + 'static,
{
    router
        .layer(axum::middleware::from_fn_with_state(
            scope,
            kiosk_scope::kiosk_gate,
        ))
        .layer(axum::middleware::from_fn_with_state(
            sessions,
            auth::require_signed_in,
        ))
}

/// The store, as the kiosk gate asks it.
fn scope_of<S>(edge: &Arc<Edge<S>>) -> Arc<dyn kiosk_scope::KioskScope>
where
    S: EdgeStore + Send + Sync + 'static,
{
    Arc::clone(edge) as Arc<dyn kiosk_scope::KioskScope>
}

/// Session: a paired device signs a person in and out here, so these sit behind the paired gate but
/// not the signed-in one.
fn session_routes<S>(edge: Arc<Edge<S>>, sessions: Arc<Sessions>) -> Router
where
    S: EdgeStore + SubjectStore + Send + Sync + 'static,
{
    let lockout = edge.pin_lockout();
    Router::new()
        .route("/api/session", get(auth::current_session::<S>))
        .route("/api/session/sign-in", post(auth::sign_in::<S>))
        .route("/api/session/kiosk", post(kiosk::kiosk_sign_in::<S>))
        .route("/api/session/sign-out", post(auth::sign_out::<S>))
        .with_state(auth::SignInDeps {
            edge,
            sessions,
            lockout,
        })
}

/// The counter's order list, in its own sub-router because it needs the queue-number authority
/// beside the edge and `QueueNumberAuthority` is not dyn-compatible (ADR-0093). Behind the same
/// signed-in gate as the rest of the domain surface, and the paired gate over it.
fn counter_routes<S, Q>(edge: Arc<Edge<S>>, queue: Q, sessions: Arc<Sessions>) -> Router
where
    S: EdgeStore + SubjectStore + Send + Sync + 'static,
    Q: crate::queue::QueueNumberAuthority + 'static,
{
    let scope = scope_of(&edge);
    let ledger = Arc::clone(&edge);
    let routes = keyed(counter::router(edge, queue), &ledger);
    signed_in(routes, sessions, scope)
}

/// Binding a terminal's print agent, in its own sub-router for the same reason and behind the
/// same two gates: `PrintAgents` is not dyn-compatible either, and ADR-0112 puts these two writes
/// behind a *manager*, with the read the till's binding screen draws them from — the permission
/// is checked in the handler, over the published roster.
fn binding_routes<S, A>(edge: Arc<Edge<S>>, agents: A, sessions: Arc<Sessions>) -> Router
where
    S: EdgeStore + Send + Sync + 'static,
    A: crate::print_agent::PrintAgents + 'static,
{
    let scope = scope_of(&edge);
    signed_in(print_agent::router(edge, agents), sessions, scope)
}

/// Minting the pairing code for the next device (ADR-0118) and retiring one (ADR-0158 decision
/// 8): their own sub-router for the same reason — they read the published roster off the
/// application `Edge`, which is generic over the store — and behind the same two gates. A paired
/// device *and* a signed-in manager, because issuing a credential and taking one back are both
/// stronger acts than holding a token.
fn code_routes<S>(edge: Arc<Edge<S>>, pairing: Arc<Pairing>, sessions: Arc<Sessions>) -> Router
where
    S: EdgeStore + Send + Sync + 'static,
{
    let scope = scope_of(&edge);
    signed_in(pair::manager_routes(edge, pairing), sessions, scope)
}

/// Parses a ULID from a path segment. `None` if it is not a ULID, which every handler turns into a
/// [`bad_request`].
pub(crate) fn parse_ulid(id: &str) -> Option<Ulid> {
    Ulid::from_str(id).ok()
}

/// The `400` for a path segment that is not a ULID.
pub(crate) fn bad_request(what: &'static str) -> Response {
    refusal(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", what.to_owned())
}

/// A refusal: the status, the stable [`ERROR_REASON_HEADER`] token, and the English sentence.
fn refusal(status: StatusCode, reason: &'static str, message: String) -> Response {
    (
        status,
        [(ERROR_REASON_HEADER, HeaderValue::from_static(reason))],
        message,
    )
        .into_response()
}

/// A `PERMISSION_DENIED` refusal naming the permission the person lacks and its label's translation
/// key in two headers (ADR-0294 decision 4); the body stays the English sentence it was.
pub(crate) fn permission_refusal(
    status: StatusCode,
    message: String,
    permission_id: &'static str,
) -> Response {
    (
        status,
        [
            (
                ERROR_REASON_HEADER,
                HeaderValue::from_static("PERMISSION_DENIED"),
            ),
            (
                MISSING_PERMISSION_HEADER,
                HeaderValue::from_static(permission_id),
            ),
        ],
        // A permission id is ASCII by its catalogue's own test, so the key is a valid value; a
        // value that were not is left off rather than failing the refusal.
        HeaderValue::from_str(&pos_proto::error::permission_label_key(permission_id))
            .map(|key| [(MISSING_PERMISSION_LABEL_KEY_HEADER, key)])
            .ok(),
        message,
    )
        .into_response()
}

/// The stable token for a failure kind — what a device translates, where the body is what a log
/// reads. One per [`AppError`] variant, and one per [`DomainError`] rule, so a till can tell "the
/// bill is underpaid" from "you may not do that" without parsing English.
///
/// A token, once shipped, keeps its meaning: a till built against it translates it, and renaming it
/// would silently turn a translated message back into an English one. Add; never rename.
pub(crate) fn error_reason(error: &AppError) -> &'static str {
    match error {
        AppError::Domain(inner) => domain_reason(inner),
        AppError::StoreBusy => "STORE_BUSY",
        AppError::NoOpenOrder => "NO_OPEN_ORDER",
        AppError::UnknownLine => "UNKNOWN_LINE",
        AppError::ComponentVoidRefused => "COMBO_COMPONENT_VOID_REFUSED",
        AppError::PaymentExceedsRemaining => "PAYMENT_EXCEEDS_REMAINING",
        AppError::PartPaymentsOff => "PART_PAYMENTS_OFF",
        AppError::DiscountEntryOff => "DISCOUNT_ENTRY_OFF",
        AppError::BillPartPaid => "BILL_PART_PAID",
        AppError::BillRatesChanged => "BILL_RATES_CHANGED",
        AppError::AlreadyComped => "ALREADY_COMPED",
        AppError::RecallTooLate => "RECALL_TOO_LATE",
        AppError::UnroutableLine => "UNROUTABLE_LINE",
        AppError::UnknownOrder => "UNKNOWN_ORDER",
        AppError::BillAlreadyOpen => "BILL_ALREADY_OPEN",
        AppError::OrderNotEmpty => "ORDER_NOT_EMPTY",
        AppError::NothingToBill => "NOTHING_TO_BILL",
        AppError::NotSettled => "NOT_SETTLED",
        AppError::ReceiptFromAnotherDay => "RECEIPT_FROM_ANOTHER_DAY",
        AppError::UnknownBill => "UNKNOWN_BILL",
        AppError::NothingToPrint => "NOTHING_TO_PRINT",
        AppError::CheckRequired => "CHECK_REQUIRED",
        AppError::BillsOnDifferentTables => "BILLS_ON_DIFFERENT_TABLES",
        AppError::BillsOnDifferentOrders => "BILLS_ON_DIFFERENT_ORDERS",
        AppError::BillTermsDiffer => "BILL_TERMS_DIFFER",
        AppError::UnknownShift => "UNKNOWN_SHIFT",
        AppError::ShiftAlreadyOpen => "SHIFT_ALREADY_OPEN",
        AppError::NotATill => "NOT_A_TILL",
        AppError::OpenShiftRequired => "OPEN_SHIFT_REQUIRED",
        AppError::AwaitingStaffConfirmation => "AWAITING_STAFF_CONFIRMATION",
        AppError::OrderRejected => "ORDER_REJECTED",
        AppError::NotAwaitingStaffConfirmation => "NOT_AWAITING_STAFF_CONFIRMATION",
        AppError::ReasonCodeNotValid => "REASON_CODE_NOT_VALID",
        AppError::VoidReasonNotValid => "VOID_REASON_NOT_VALID",
        AppError::CashReasonNotValid => "CASH_REASON_NOT_VALID",
        AppError::GuestLabelOff => "GUEST_LABEL_OFF",
        AppError::RecipientOff => "RECIPIENT_OFF",
        AppError::CloseReasonNotValid => "CLOSE_REASON_NOT_VALID",
        AppError::ShiftNotOpen => "SHIFT_NOT_OPEN",
        AppError::DrawerDayEnded => "DRAWER_DAY_ENDED",
        AppError::DrawerCounted => "DRAWER_COUNTED",
        AppError::VarianceReasonRequired(_) => "VARIANCE_REASON_REQUIRED",
        AppError::DrawerAssignedToAnother => "DRAWER_ASSIGNED_TO_ANOTHER",
        AppError::AssigneeRequired => "ASSIGNEE_REQUIRED",
        AppError::CountDoesNotAddUp => "COUNT_DOES_NOT_ADD_UP",
        AppError::NotTheShiftHandedOver => "NOT_THE_SHIFT_HANDED_OVER",
        AppError::ModifierSelectionInvalid => "MODIFIER_SELECTION_INVALID",
        AppError::ChannelNotAccepted => "CHANNEL_NOT_ACCEPTED",
        AppError::EInvoiceSymbolMissing => "E_INVOICE_SYMBOL_MISSING",
        AppError::ItemNotSellable => "ITEM_NOT_SELLABLE",
        AppError::UnknownCode => "UNKNOWN_CODE",
        AppError::PriceLabelNotOpenPrice => "PRICE_LABEL_NOT_OPEN_PRICE",
        AppError::WeightLabelNotSold => "WEIGHT_LABEL_NOT_SOLD",
        AppError::Weighing(WeighError::Required) => "WEIGHT_REQUIRED",
        AppError::Weighing(WeighError::NotSoldByWeight) => "NOT_SOLD_BY_WEIGHT",
        AppError::Weighing(WeighError::BelowMinimum { .. }) => "WEIGHT_BELOW_MINIMUM",
        // `WeighError` is non-exhaustive: a reason this build has not named is out of bounds too.
        AppError::Weighing(_) => "WEIGHT_ABOVE_MAXIMUM",
        AppError::ManualWeightNotAllowed => "MANUAL_WEIGHT_NOT_ALLOWED",
        AppError::ScaleNotSettled => "SCALE_NOT_SETTLED",
        AppError::ScaleAbsent => "SCALE_ABSENT",
        AppError::Card(refusal) => refusal.reason(),
        AppError::CustomEntryRefused(_) => "CUSTOM_ENTRY_REFUSED",
        AppError::UnknownObject => "UNKNOWN_OBJECT",
        AppError::UnknownCustomRecord => "UNKNOWN_CUSTOM_RECORD",
        AppError::UnknownSubject => "UNKNOWN_SUBJECT",
        AppError::AlreadyFired => "ALREADY_FIRED",
        AppError::ApprovalRequired => "APPROVAL_REQUIRED",
        AppError::ApprovalRefused => "APPROVAL_REFUSED",
        AppError::ApproverLockedOut => "APPROVER_LOCKED_OUT",
        AppError::Superseded => "SUPERSEDED",
        AppError::FlowPrerequisiteUnmet { .. } => "FLOW_PREREQUISITE_UNMET",
        AppError::Port(_) => "STORE_UNAVAILABLE",
        AppError::Clock | AppError::Encode(_) => "INTERNAL",
    }
}

/// [`error_reason`] for a domain rule: one stable token per [`DomainError`] variant.
fn domain_reason(inner: &DomainError) -> &'static str {
    match inner {
        DomainError::Money(_) => "MONEY_INVALID",
        DomainError::Transition(_) => "TRANSITION_REFUSED",
        DomainError::PaymentsDoNotSumToTotal { .. } => "PAYMENTS_DO_NOT_SUM_TO_TOTAL",
        DomainError::NegativeChange => "NEGATIVE_CHANGE",
        DomainError::ReductionExceedsBill { .. } => "REDUCTION_EXCEEDS_BILL",
        DomainError::NotAPartition { .. } => "SPLIT_NOT_A_PARTITION",
        DomainError::TaxRateNotConfigured { .. } => "TAX_RATE_NOT_CONFIGURED",
        // The edge reads a bill's lines and its class bases from one snapshot, so this is a
        // broken invariant rather than a refusal, and answers as a server error.
        DomainError::LinesDoNotMatchBases => "LINES_DO_NOT_MATCH_BASES",
        // A waive the bill cannot take (ADR-0159 decision 5).
        DomainError::FeeNotOnBill => "FEE_NOT_ON_BILL",
        DomainError::FeeNotWaivable => "FEE_NOT_WAIVABLE",
        // An override outside its bounds (ADR-0219 decision 2).
        DomainError::PriceOutOfRange { .. } => "PRICE_OUT_OF_RANGE",
        // A void after payment the till may not make (ADR-0184 decisions 7 and 8).
        DomainError::SettledVoidWindowClosed { .. } => "SETTLED_VOID_WINDOW_CLOSED",
        DomainError::EInvoiceIssued => "E_INVOICE_ISSUED",
        DomainError::CorrectionNotNeeded => "CORRECTION_NOT_NEEDED",
        // A discount entered as a rate (ADR-0314 decisions 1 and 3).
        DomainError::DiscountRateOutOfRange => "DISCOUNT_RATE_OUT_OF_RANGE",
        DomainError::DiscountRoundsToNothing => "DISCOUNT_ROUNDS_TO_NOTHING",
        DomainError::Empty { .. } => "EMPTY",
        DomainError::PermissionDenied { .. } => "PERMISSION_DENIED",
        DomainError::CapabilityDisabled { .. } => "CAPABILITY_DISABLED",
        // `DomainError` is non-exhaustive: a rule added later reads as a refusal until it is
        // given a token of its own.
        _ => "COMMAND_REFUSED",
    }
}

/// Maps a refused or failed command to a status — the one place the edge decides which HTTP code a
/// failure kind is, so every domain route answers the same way.
///
/// A refused command (an illegal transition, a missing permission, a disabled capability, or a
/// table/line/bill/shift that is not in a state the command applies to) is the caller's fault, so it
/// is `409 Conflict` rather than `500`. An unreachable store is `503`; a clock or encoding failure is
/// the edge's own `500`, and so is a bill whose lines do not come to its class bases, which the
/// edge reads from one snapshot and so can only be a broken invariant (ADR-0159).
/// A rule the core enforces, refused: a conflict, naming the missing permission where that is the
/// rule (ADR-0294 decision 4), except the edge's own broken invariant, a server error (ADR-0159).
fn domain_refusal(inner: &DomainError, reason: &'static str) -> Response {
    match inner {
        DomainError::LinesDoNotMatchBases => {
            refusal(StatusCode::INTERNAL_SERVER_ERROR, reason, inner.to_string())
        }
        DomainError::PermissionDenied { permission } => {
            permission_refusal(StatusCode::CONFLICT, inner.to_string(), permission)
        }
        _ => refusal(StatusCode::CONFLICT, reason, inner.to_string()),
    }
}

pub(crate) fn error_response(error: &AppError) -> Response {
    let reason = error_reason(error);
    match error {
        AppError::Domain(inner) => domain_refusal(inner, reason),
        // The one refusal with a body to read: the drawers still owed a reason, with the figures the
        // till shows beside its reasons (ADR-0167 decision 12).
        AppError::VarianceReasonRequired(shifts) => {
            shifts::variance_reasons_required(reason, error.to_string(), shifts)
        }
        AppError::NoOpenOrder
        | AppError::UnknownLine
        | AppError::PaymentExceedsRemaining
        | AppError::PartPaymentsOff
        | AppError::DiscountEntryOff
        | AppError::BillPartPaid
        | AppError::BillRatesChanged
        | AppError::AlreadyComped
        | AppError::RecallTooLate
        | AppError::UnroutableLine
        | AppError::UnknownOrder
        | AppError::BillAlreadyOpen
        | AppError::OrderNotEmpty
        | AppError::NothingToBill
        | AppError::NotSettled
        | AppError::ReceiptFromAnotherDay
        | AppError::UnknownBill
        | AppError::NothingToPrint
        | AppError::CheckRequired
        | AppError::BillsOnDifferentTables
        | AppError::BillsOnDifferentOrders
        | AppError::BillTermsDiffer
        | AppError::UnknownShift
        | AppError::ShiftAlreadyOpen
        | AppError::NotATill
        | AppError::OpenShiftRequired
        | AppError::AwaitingStaffConfirmation
        | AppError::OrderRejected
        | AppError::NotAwaitingStaffConfirmation
        | AppError::ReasonCodeNotValid
        | AppError::VoidReasonNotValid
        | AppError::CashReasonNotValid
        | AppError::GuestLabelOff
        | AppError::RecipientOff
        | AppError::CloseReasonNotValid
        | AppError::ShiftNotOpen
        | AppError::DrawerDayEnded
        | AppError::DrawerCounted
        | AppError::DrawerAssignedToAnother
        | AppError::AssigneeRequired
        | AppError::NotTheShiftHandedOver
        | AppError::ModifierSelectionInvalid
        | AppError::ComponentVoidRefused
        | AppError::ChannelNotAccepted
        | AppError::EInvoiceSymbolMissing
        | AppError::ItemNotSellable
        | AppError::UnknownCode
        | AppError::PriceLabelNotOpenPrice
        | AppError::WeightLabelNotSold
        | AppError::Weighing(_)
        | AppError::ManualWeightNotAllowed
        | AppError::ScaleNotSettled
        | AppError::ScaleAbsent
        | AppError::UnknownObject
        | AppError::UnknownCustomRecord
        | AppError::UnknownSubject
        | AppError::AlreadyFired
        | AppError::FlowPrerequisiteUnmet { .. } => {
            refusal(StatusCode::CONFLICT, reason, error.to_string())
        }
        // A missing or refused manager PIN is an authorisation failure, not a state conflict: the
        // command is well-formed and applies to the record, and the only thing missing is the
        // authority to run it. `403` and not `401`, because the *caller* is authenticated — it is
        // the act that needs a second person (`docs/pos-spec.md` §9, §11.4).
        //
        // A superseded box joins them (ADR-0123): what is missing is the *machine's* authority, because a
        // replacement holds this store's lease. Trying again does not help, so it is not `503`.
        AppError::ApprovalRequired
        | AppError::ApprovalRefused
        | AppError::ApproverLockedOut
        | AppError::Superseded => refusal(StatusCode::FORBIDDEN, reason, error.to_string()),
        // The request contradicts itself, so no state of the drawer would make it apply (ADR-0186).
        // An entry that does not fit its declarations cannot apply in any state (ADR-0194).
        AppError::CountDoesNotAddUp | AppError::CustomEntryRefused(_) => {
            refusal(StatusCode::UNPROCESSABLE_ENTITY, reason, error.to_string())
        }
        AppError::Card(card) => card::refusal_response(*card, reason),
        AppError::StoreBusy => refusal(StatusCode::SERVICE_UNAVAILABLE, reason, error.to_string()),
        AppError::Port(_) => refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            reason,
            "the store is unavailable".to_owned(),
        ),
        AppError::Clock | AppError::Encode(_) => refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            reason,
            "the edge could not apply the command".to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use pos_core::error::DomainError;

    use super::{
        ERROR_REASON_HEADER, MISSING_PERMISSION_HEADER, MISSING_PERMISSION_LABEL_KEY_HEADER,
        error_reason, error_response,
    };
    use crate::app::AppError;

    /// A bill whose lines do not come to its class bases is the edge's own broken invariant
    /// (ADR-0159): a server error under a token of its own, where every other rule the core
    /// enforces stays a refusal.
    #[test]
    fn lines_that_are_not_the_bills_answer_as_a_server_error() {
        let broken = AppError::Domain(DomainError::LinesDoNotMatchBases);
        assert_eq!(error_reason(&broken), "LINES_DO_NOT_MATCH_BASES");
        let response = error_response(&broken);
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            response
                .headers()
                .get(ERROR_REASON_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("LINES_DO_NOT_MATCH_BASES")
        );
        let refused = error_response(&AppError::Domain(DomainError::NegativeChange));
        assert_eq!(refused.status(), StatusCode::CONFLICT);
    }

    /// A merge across orders is the caller's to fix, so a refusal under a token of its own.
    #[test]
    fn a_merge_across_orders_is_a_conflict_with_its_own_token() {
        let refused = error_response(&AppError::BillsOnDifferentOrders);
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert_eq!(
            refused
                .headers()
                .get(ERROR_REASON_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("BILLS_ON_DIFFERENT_ORDERS")
        );
    }

    /// A refusal for a missing permission names it and its label's key beside the reason, and keeps
    /// the status and body it had (ADR-0294 decision 4).
    #[test]
    fn a_permission_refusal_names_the_permission_and_its_label_key() {
        let refused = AppError::Domain(DomainError::PermissionDenied {
            permission: "sales.line.void",
        });
        let response = error_response(&refused);
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        assert_eq!(
            header(ERROR_REASON_HEADER).as_deref(),
            Some("PERMISSION_DENIED")
        );
        assert_eq!(
            header(MISSING_PERMISSION_HEADER).as_deref(),
            Some("sales.line.void")
        );
        assert_eq!(
            header(MISSING_PERMISSION_LABEL_KEY_HEADER).as_deref(),
            Some("permission.sales.line.void")
        );
        let other = error_response(&AppError::NoOpenOrder);
        assert!(other.headers().get(MISSING_PERMISSION_HEADER).is_none());
    }
}
