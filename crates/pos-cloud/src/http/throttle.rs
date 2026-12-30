// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which address a request came from, and how often it may ask.

use axum::extract::{Request, State};
use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use pos_cloud_api::response::api_error;
use pos_cloud_devices::routes::CLAIM_PATH;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;

use super::header_str;
use crate::auth::rate_limit::SlidingRateLimiter;

/// How many proxies in front of this process are trusted to have appended to `X-Forwarded-For`,
/// when the configuration does not say.
///
/// One: the Caddy that terminates TLS ([ADR-0044](../../../../docs/adr/0044-fork-and-deploy.md)), which
/// is every TLS posture except `TLS_MODE=external`. A deployment whose own load balancer or ingress
/// terminates upstream has two, and sets
/// [`crate::config::CloudConfig::trusted_proxy_hops`] accordingly —
/// [ADR-0090](../../../../docs/adr/0090-tls-postures.md) derives it from the posture in `bootstrap.sh`
/// so it is not a value anyone has to remember. Under-counting is the safe direction to be wrong in
/// (the client can choose its bucket); over-counting collapses everyone behind one proxy into a
/// single bucket. Neither is acceptable, which is why this is configuration and not a guess.
pub(super) const DEFAULT_TRUSTED_PROXY_HOPS: usize = 1;

/// The client IP for an admin request, taken from the **trusted** tail of `X-Forwarded-For`.
///
/// # Why the tail, and not the head
///
/// `X-Forwarded-For` is an append-only chain, and Caddy's `reverse_proxy` appends rather than
/// replaces. So a request that arrives carrying its own `X-Forwarded-For: 203.0.113.9` reaches this
/// process as `203.0.113.9, <the address Caddy actually saw>`. Everything to the left of the hops we
/// put there ourselves is **attacker-supplied text**, not an address.
///
/// This function used to return the *first* hop, and its own documentation said the value was "never
/// trusted for authorization" — true when it was written, because it only decorated the session list.
/// It stopped being true when [`super::admin_login`] began using it as the sole sliding-window rate-limit
/// key: a guesser could then send a fresh fake header per attempt, land in a fresh bucket every time,
/// and never meet the throttle at all. Counting from the right fixes that, because the rightmost
/// `trusted_hops` entries are the only ones this deployment wrote.
///
/// # Why the count is a parameter
///
/// It is a property of the *deployment*, not of the code: one hop behind the bundled Caddy, two when
/// a load balancer terminates TLS in front of it. It arrives from
/// [`crate::config::CloudConfig::trusted_proxy_hops`], which `bootstrap.sh` derives from `TLS_MODE`
/// ([ADR-0090](../../../../docs/adr/0090-tls-postures.md)). A value of `0` is refused at config load;
/// were it to reach here it would resolve to `None` for every request, which over-throttles rather
/// than exempts.
///
/// `None` when the header is absent, which is what a request that did not come through the proxy
/// looks like. Callers key that as one shared bucket — over-throttling a direct caller rather than
/// exempting it, so an absent header cannot be a way through either.
///
/// `X-Real-IP` is deliberately **not** consulted as a fallback: it is a single client-settable value
/// with no chain to count back along, so honouring it would reopen exactly the hole this closes.
pub(crate) fn client_ip(headers: &HeaderMap, trusted_hops: usize) -> Option<&str> {
    let chain = header_str(headers, "x-forwarded-for")?;
    let hops: Vec<&str> = chain.split(',').map(str::trim).collect();
    // Take the leftmost hop this deployment is responsible for: with one trusted proxy that is the
    // last entry, the address Caddy itself observed. `saturating_sub` keeps a short chain (a proxy
    // that sent no chain, or a hop count larger than the chain) at the first entry rather than
    // panicking — the conservative end, since the first entry of a too-short chain is the only
    // address there is.
    hops.get(hops.len().saturating_sub(trusted_hops))
        .copied()
        .filter(|ip| !ip.is_empty())
}

/// A `429 Too Many Requests` for a rate-limited sign-in, with a `Retry-After` in seconds
/// ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 5). Generic — it says
/// nothing about whether the credential was right, and the throttle runs before the credential check,
/// so it cannot become an oracle.
pub(super) fn too_many_login_attempts(retry_after_secs: u64) -> Response {
    too_many_requests(
        "too many sign-in attempts; try again later",
        retry_after_secs,
    )
}

/// A `429` on the AIP-193 envelope with a `Retry-After` the caller can honour.
///
/// One helper for every throttled surface, so a client that learns to back off on one learns it for
/// all of them: same `RESOURCE_EXHAUSTED` status, same header, only the message differs. The
/// `Retry-After` is whole seconds and never below one, so a sub-second wait still tells a caller to
/// hold rather than retry immediately.
pub(crate) fn too_many_requests(message: &str, retry_after_secs: u64) -> Response {
    let mut response = api_error(ErrorStatus::ResourceExhausted, message);
    if let Ok(value) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        response.headers_mut().insert(RETRY_AFTER, value);
    }
    response
}

/// The one route [`throttle_sync`] guards on its own, much smaller budget: the unauthenticated code
/// exchange (`docs/pos-spec.md` §16, "device activation codes … are rate-limited"). It had no limit
/// at all, so nothing but the code space stood between a script and a guessing run, and every guess
/// cost a database lookup.
const ACTIVATE_PATH: &str = "/activate";

/// Code exchanges allowed per client within [`ACTIVATE_WINDOW_SECS`]. A technician mistypes a code
/// a few times; a box activates once. Ten leaves room for the first and none for a guessing run.
pub(super) const ACTIVATE_MAX_ATTEMPTS: usize = 10;

/// The sliding window [`ACTIVATE_MAX_ATTEMPTS`] counts over, in seconds.
pub(super) const ACTIVATE_WINDOW_SECS: u64 = 600;

/// Collection polls sit under this prefix, and get [`CLAIM_COLLECT_MAX_POLLS`] of their own.
const CLAIM_COLLECT_PREFIX: &str = "/claim/";

/// Collection polls allowed per client within [`CLAIM_COLLECT_WINDOW_SECS`]: one every five seconds,
/// with room for a second box claimed from the same shop.
pub(super) const CLAIM_COLLECT_MAX_POLLS: usize = 120;

/// The sliding window [`CLAIM_COLLECT_MAX_POLLS`] counts over, in seconds.
pub(super) const CLAIM_COLLECT_WINDOW_SECS: u64 = 300;

/// Delivery vendors' own webhooks sit under this prefix
/// ([`crate::connectors::route`]), and get [`CONNECTOR_MAX_PER_CLIENT`] of their own before any
/// signature is checked ([ADR-0283](../../../../docs/adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
/// decision 3, security finding V1).
const CONNECTOR_PREFIX: &str = "/connectors/";

/// Vendor webhooks one client address may send within [`CONNECTOR_WINDOW_SECS`], before the
/// signature is checked. A vendor sends every tenant's webhooks from a few addresses, so this is
/// five times one connection's verified budget; a prober spends only its own address's share and
/// never the connection's, which is charged only once the signature verifies.
pub(super) const CONNECTOR_MAX_PER_CLIENT: usize = 100;

/// The sliding window [`CONNECTOR_MAX_PER_CLIENT`] counts over, in seconds.
pub(super) const CONNECTOR_WINDOW_SECS: u64 = 1;

/// The prefix [`throttle_sync`] guards. Every store-facing route sits under it (ADR-0097 moved the
/// two that did not), so one prefix check covers config-pull, the heartbeat, the update report, the
/// artifact fetch, the device proposals and the order relay.
const SYNC_PREFIX: &str = "/sync/";

/// Throttles the store-facing `/sync/*` surface before authentication (roadmap **Q5**).
///
/// A layer rather than a check in each handler: there are six `/sync` routes and "the store-facing
/// surface has a budget" is one behaviour, not six. It runs before the credential is verified,
/// which is the point — a wedged or hostile box should cost a header comparison, not a key lookup
/// and a database round trip, per iteration.
///
/// Keyed on the client connection, **not** the store. The store id is in the caller-supplied path,
/// so keying on it would let anyone spell a shop's id and exhaust that shop's budget; the
/// connection is the only identity that exists this early. Behind the P8 reverse proxy the real
/// client arrives in `X-Forwarded-For`, which is why the key goes through [`client_ip`] and its
/// `trusted_proxy_hops` ([ADR-0090](../../../../docs/adr/0090-tls-postures.md)) rather than the socket
/// peer — otherwise every store would share the proxy's one budget.
///
/// Requests to any other prefix pass straight through, so the layer can be applied to the whole
/// composed service without touching `/admin`, `/v1` or the console SPA.
pub async fn throttle_sync<C>(
    State(throttle): State<SyncThrottle<C>>,
    request: Request,
    next: Next,
) -> Response
where
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let path = request.uri().path();
    let (limiter, refusal) = if path.starts_with(SYNC_PREFIX) {
        (
            &throttle.limiter,
            "too many requests to the store sync surface; try again later",
        )
    } else if path == ACTIVATE_PATH || path == CLAIM_PATH {
        (
            &throttle.activate_limiter,
            "too many activation attempts; try again later",
        )
    } else if path.starts_with(CLAIM_COLLECT_PREFIX) {
        (
            &throttle.collect_limiter,
            "too many claim polls; try again later",
        )
    } else if path.starts_with(CONNECTOR_PREFIX) {
        (
            &throttle.connector_limiter,
            "too many webhooks from this address; try again later",
        )
    } else {
        return next.run(request).await;
    };
    let ip = client_ip(request.headers(), throttle.trusted_proxy_hops);
    let keys = [format!("ip:{}", ip.unwrap_or("unknown"))];
    if let Err(retry_after_secs) = limiter.check_and_record(&keys, throttle.clock.now()) {
        return too_many_requests(refusal, retry_after_secs);
    }
    next.run(request).await
}

/// What [`throttle_sync`] needs: the limiter, how many proxies to trust when reading the client
/// address, and the clock.
///
/// The clock is the port, read once per request, not a captured instant — a captured one would
/// freeze the window at start-up and the limit would never drain.
#[derive(Clone, Debug)]
pub struct SyncThrottle<C> {
    pub(super) limiter: SlidingRateLimiter,
    /// `/activate`'s own budget, independent of `/sync`'s so a busy store's polling cannot lock a
    /// technician out of activating the next box.
    pub(super) activate_limiter: SlidingRateLimiter,
    /// The claim-collection polls' budget, apart from the rest so a box waiting to be claimed cannot
    /// spend a technician's activation attempts.
    pub(super) collect_limiter: SlidingRateLimiter,
    /// Vendor webhooks' pre-signature budget, per client address (security finding V1).
    pub(super) connector_limiter: SlidingRateLimiter,
    pub(super) trusted_proxy_hops: usize,
    pub(super) clock: C,
}
