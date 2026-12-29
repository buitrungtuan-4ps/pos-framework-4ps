// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How long a request may take before the edge answers `408`, and how long one that takes a card may.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::IntoResponse as _;

use crate::app::Edge;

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
/// Applied by the caller to the **fully merged** application, for the reason [`super::stamp_version`] is:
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
fn takes_a_card(method: &Method, path: &str) -> bool {
    method == Method::POST
        && path
            .strip_prefix("/api/bills/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, rest)| rest == "card")
}
