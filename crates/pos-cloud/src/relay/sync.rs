// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The relay's store-facing routes: a store long-polls its queued orders and acks each outcome.

use core::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};

use pos_ports::PortError;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{ConfigVersionId, StoreId};

use super::config_news::{self, CONFIG_VERSION_HEADER, ConfigNews};
use super::{
    FALLBACK_INTERVAL, LONGPOLL_CAP, OrderQueueId, OrderQueueStore, PULL_BATCH, QueuedOrderPayload,
    StoreOutcome,
};
use crate::auth::apikey::{ApiKeyStore, Scope};
use crate::auth::bearer::{authenticate, require_scope, require_store};
use crate::http::{api_error, parse_ulid_fields};
use crate::wake::RelayWake;

/// The collaborators the store-facing order routes compose.
struct SyncState<Q, K, C, W> {
    queue: Q,
    keys: K,
    clock: C,
    /// The long-poll hold cap — a field so tests can drive it to zero.
    longpoll_cap: Duration,
    /// The signal this router waits on for an enqueue, and raises on an ack
    /// ([ADR-0062](../../../../docs/adr/0062-the-relay-wake.md)).
    wake: W,
    /// What a held request says of the store's configuration (ADR-0376); `None` says nothing.
    news: Option<ConfigNews>,
}

impl<Q: Clone, K: Clone, C: Clone, W: Clone> Clone for SyncState<Q, K, C, W> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            keys: self.keys.clone(),
            clock: self.clock.clone(),
            longpoll_cap: self.longpoll_cap,
            wake: self.wake.clone(),
            news: self.news.clone(),
        }
    }
}

/// Builds the store-facing order sync router: pull pending orders, ack an outcome. Store-initiated
/// and scoped by [`Scope::RelayOrders`]; merged into the app router, so the `CloudApp` generics do not
/// grow. `news` is what a held request tells the store of its configuration.
pub fn orders_sync_router<Q, K, C, W>(
    queue: Q,
    keys: K,
    clock: C,
    wake: W,
    news: ConfigNews,
) -> Router
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    routes(SyncState {
        queue,
        keys,
        clock,
        longpoll_cap: LONGPOLL_CAP,
        wake,
        news: Some(news),
    })
}

/// [`orders_sync_router`] with an explicit long-poll cap (tests pass zero for an immediate answer),
/// and nothing said of the configuration.
pub fn orders_sync_router_with_cap<Q, K, C, W>(
    queue: Q,
    keys: K,
    clock: C,
    wake: W,
    longpoll_cap: Duration,
) -> Router
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    routes(SyncState {
        queue,
        keys,
        clock,
        longpoll_cap,
        wake,
        news: None,
    })
}

/// The two routes over `state`.
fn routes<Q, K, C, W>(state: SyncState<Q, K, C, W>) -> Router
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    Router::new()
        .route(
            "/sync/stores/{store_id}/orders",
            get(pull_orders::<Q, K, C, W>),
        )
        .route(
            "/sync/stores/{store_id}/orders/{queued_id}/ack",
            post(ack_order::<Q, K, C, W>),
        )
        .with_state(state)
}

/// What a store may say with its pull.
#[derive(Debug, Deserialize)]
struct PullQuery {
    /// The configuration version it was last told of (ADR-0376), empty for none. Absent from an older
    /// store.
    #[serde(default)]
    told_config_version_id: Option<String>,
}

impl PullQuery {
    /// What the store was told, or `None` when it does not ask to hear of its configuration.
    #[expect(
        clippy::result_large_err,
        reason = "the refusal is the response itself"
    )]
    fn told(&self) -> Result<Option<config_news::Told>, Response> {
        match self.told_config_version_id.as_deref() {
            None => Ok(None),
            Some("") => Ok(Some(None)),
            Some(id) => parse_ulid_fields([("told_config_version_id", id)])
                .map(|[id]| Some(Some(ConfigVersionId::new(id)))),
        }
    }
}

/// One pending order on the wire, for the pull response.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct PendingOrderDto {
    queued_id: String,
    order: QueuedOrderPayload,
    /// The store was handed this order before and its time has passed since. The store reports the order
    /// it holds under the reference, or a refusal of class `expired`, and makes nothing (ADR-0348). Left
    /// out when it is not so.
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    late: bool,
}

#[utoipa::path(
    get,
    path = "/sync/stores/{store_id}/orders",
    security(("device_credential" = ["relay_orders"])),
    params(
        ("store_id" = String, Path, description = "The store, a ULID. It must be the credential's own"),
        ("told_config_version_id" = Option<String>, Query, description = "The configuration version the store was last told of, a ULID, or empty \
                                      when it was told of none. The request then also ends when the store has \
                                      another. Left out, the request says nothing of the configuration (ADR-0376)"),
    ),
    responses(
        (status = 200, body = [PendingOrderDto], headers(
            ("pos-config-version-id" = String, description = "The store's newest configuration version, or empty when it has none. Sent \
                                      when `told_config_version_id` was"),
        ), description = "The store's pending relayed orders, each with its `queued_id` and the \
                                      `order`. Held open for a bounded wait while there are none, and empty \
                                      if none arrives, or as soon as the store's configuration has a version \
                                      it was not told of"),
        (status = 400, description = "store_id or told_config_version_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No credential, or one the cloud does not accept: one answer for every \
                                      credential problem", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The credential lacks the `relay_orders` scope, or belongs to another \
                                      store", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 429, description = "Too many requests to the store sync surface: `Retry-After` says when \
                                      to try again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The credential store, or the order queue, is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 500, description = "The order queue failed", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "order relay",
)]
/// `GET /sync/stores/{store_id}/orders` — the store pulls its pending batch (bounded long-poll).
async fn pull_orders<Q, K, C, W>(
    State(state): State<SyncState<Q, K, C, W>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Query(query): Query<PullQuery>,
) -> Response
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::RelayOrders) {
        return forbidden.into_response();
    }
    let store_id = match parse_ulid_fields([("store_id", &store_id)]) {
        Ok([store_id]) => StoreId::new(store_id),
        Err(refusal) => return refusal,
    };
    if let Err(forbidden) = require_store(&grant, store_id) {
        return forbidden.into_response();
    }
    let told = match query.told() {
        Ok(told) => told,
        Err(refusal) => return refusal,
    };
    let news = state.news.as_ref().zip(told);

    // Answer immediately if anything is pending; otherwise hold the request open, re-checking, until
    // the cap. The store still initiated the connection — this is its own outbound wait, not a push.
    let deadline = tokio::time::Instant::now() + state.longpoll_cap;
    // Subscribe before the first read: an order enqueued between the read and the wait would
    // otherwise be missed and cost this store a whole fallback interval (ADR-0062).
    let mut parked = state.wake.subscribe_queued(grant.tenant(), store_id);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let look = match news {
            Some((news, told)) => Some(news.look(grant.tenant(), store_id, told).await),
            None => None,
        };
        let pending = state
            .queue
            .pull_pending(grant.tenant(), store_id, PULL_BATCH)
            .await;
        // An order goes at once; a new version alone waits for the store's spacing.
        let to_tell = match (&pending, news, &look) {
            (Ok(pending), Some((news, _)), Some(look)) if pending.is_empty() && look.news => {
                Some(news.wait_to_tell(store_id))
            }
            _ => None,
        };
        match pending {
            Ok(pending)
                if !pending.is_empty()
                    || remaining.is_zero()
                    || to_tell == Some(Duration::ZERO) =>
            {
                let body: Vec<PendingOrderDto> = pending
                    .into_iter()
                    .map(|order| PendingOrderDto {
                        queued_id: order.queued_id.to_string(),
                        order: order.payload,
                        late: order.late,
                    })
                    .collect();
                let mut response = (StatusCode::OK, Json(body)).into_response();
                if let Some(named) = look.and_then(|look| look.named) {
                    response.headers_mut().insert(CONFIG_VERSION_HEADER, named);
                }
                return response;
            }
            Ok(_) => {
                // Wait for the wake or the fallback, whichever lands first, without ever sleeping
                // past the hold cap this request promised the store.
                let _woke = state
                    .wake
                    .wait_queued(
                        parked,
                        FALLBACK_INTERVAL
                            .min(remaining)
                            .min(to_tell.unwrap_or(FALLBACK_INTERVAL)),
                    )
                    .await;
                // Re-subscribe before looping back to the read, never after: an order enqueued
                // between that read and the next wait has to be buffered rather than missed.
                parked = state.wake.subscribe_queued(grant.tenant(), store_id);
            }
            Err(error) => return relay_error(&error),
        }
    }
}

#[utoipa::path(
    post,
    path = "/sync/stores/{store_id}/orders/{queued_id}/ack",
    security(("device_credential" = ["relay_orders"])),
    params(
        ("store_id" = String, Path, description = "The store, a ULID. It must be the credential's own"),
        ("queued_id" = String, Path, description = "The queued order, a ULID"),
    ),
    request_body(
        content = StoreOutcome, description = "The store's `outcome`: `accepted`, with the store's order id, its total and its queue \
                       number where the channel issues one; or `rejected`, with the refusal's `status` and \
                       `message`",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Recorded. A repeated acknowledgement also answers 204"),
        (status = 400, description = "store_id or queued_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No credential, or one the cloud does not accept: one answer for every \
                                      credential problem", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The credential lacks the `relay_orders` scope, or belongs to another \
                                      store", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 429, description = "Too many requests to the store sync surface: `Retry-After` says when \
                                      to try again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The credential store, or the order queue, is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 500, description = "The order queue failed", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "order relay",
)]
/// `POST /sync/stores/{store_id}/orders/{queued_id}/ack` — the store reports an outcome.
async fn ack_order<Q, K, C, W>(
    State(state): State<SyncState<Q, K, C, W>>,
    headers: HeaderMap,
    Path((store_id, queued_id)): Path<(String, String)>,
    Json(outcome): Json<StoreOutcome>,
) -> Response
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::RelayOrders) {
        return forbidden.into_response();
    }
    let (store_id, queued_id) =
        match parse_ulid_fields([("store_id", &store_id), ("queued_id", &queued_id)]) {
            Ok([store_id, queued_id]) => (StoreId::new(store_id), OrderQueueId::new(queued_id)),
            Err(refusal) => return refusal,
        };
    if let Err(forbidden) = require_store(&grant, store_id) {
        return forbidden.into_response();
    }

    match state
        .queue
        .record_outcome(grant.tenant(), store_id, queued_id, &outcome.kept())
        .await
    {
        // `204` whether or not it updated a pending row: acking an unknown or already-acked id is an
        // idempotent no-op, and telling the store which it was is a needless signal.
        Ok(_updated) => {
            // The write has committed, so the parked `submit` can resolve now rather than on its
            // fallback timer (ADR-0062). Signalled unconditionally: an ack that updated nothing is
            // one whose waiter has already gone, and waking nobody costs nothing.
            state.wake.reported(grant.tenant(), queued_id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => relay_error(&error),
    }
}

/// Maps a queue [`PortError`] to a response for the store-facing routes.
///
/// This was the **second** hand-written copy of the `ErrorStatus` -> HTTP code map that
/// `ErrorStatus::http_code` owns; `orders.rs` held the first, deleted in the previous slice.
/// Finding it twice is what makes it a pattern rather than an oversight — the shape was being
/// copied from one route module to the next — so both are gone and the map has one home again.
fn relay_error(error: &PortError) -> Response {
    api_error(error.status(), error.to_string())
}
