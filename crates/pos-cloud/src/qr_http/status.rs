// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A guest follows the order they sent
//! ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
//! decisions 1 to 5).
//!
//! `GET /v1/qr/order_status?reference=…&lang=…` answers the order's stage once, and
//! `GET /v1/qr/order_status/stream` with the same query and `table_token`, which the first takes in
//! its `pos-table-token` header, answers it as server-sent events: a `status` event now and at each change, a comment between to keep the connection, and the end of
//! the stream at a final stage or after `qr.status_stream_idle_secs` with no change. The stage is
//! derived on each read from the relay's row for the token's table and the guest's reference (the
//! same table-prefixed key the send used, so no other table's order can be named) and the progress
//! row the order became ([`crate::guest_progress`]).
//!
//! Streams are bounded per store per replica (`qr.status_streams_per_store`) and per replica
//! (`[guest_qr] status_streams_max`). Past either the stream route answers `429` with
//! `retry_secs`, and the page reads the JSON route instead. Both routes pass the guardrails every
//! guest read passes and count against the table's read budget; opening a stream counts once.
//! Nothing about a person is read or sent: a stage, and a reason's name from the store's list.

use core::convert::Infallible;
use core::pin::Pin;
use core::task::{Context, Poll};
use core::time::Duration;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hyper::body::Frame;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use pos_ports::dynamic::BoxFuture;
use pos_ports::order_in::OrderIn;
use pos_proto::determinism::ClockSource;
use pos_proto::error::ErrorStatus;
use pos_proto::ids::{OrderId, StoreId, TableId, TenantId};
use pos_proto::qr::PublishedQr;
use pos_proto::reason_codes::PublishedReasonCodes;

use super::{Admitted, QrState, admit_read, menu::qr_node, table_token, varies_on_token};
use crate::config_tree::ConfigTreeStore;
use crate::guest_progress::{Progress, ProgressStore};
use crate::http::api_error;
use crate::relay::{OrderQueueStore, OrderStatus, StoreOutcome};

/// The default number of status streams one replica holds in all (`[guest_qr]
/// status_streams_max`).
pub const DEFAULT_STATUS_STREAMS_MAX: usize = 2_000;

/// How many events a stream buffers for a slow reader before its writer waits.
const STREAM_BUFFER: usize = 4;

/// The guest's query.
#[derive(Debug, Deserialize)]
pub(super) struct StatusQuery {
    /// The reference the page sent the order under.
    reference: String,
    /// A BCP 47 language tag for the reason's name. Absent or malformed, the store's.
    #[serde(default)]
    lang: Option<String>,
}

/// The HMAC-signed table token in the stream's query: `EventSource` sends no header (ADR-0324
/// decision 5).
#[derive(Debug, Deserialize)]
pub(super) struct StreamToken {
    #[serde(default)]
    table_token: String,
}

/// Where a guest's order stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) enum GuestOrderStage {
    /// The zero value every wire enum carries (`docs/naming-and-api.md`); never sent.
    #[serde(rename = "GUEST_ORDER_STAGE_UNSPECIFIED")]
    #[expect(
        dead_code,
        reason = "the zero value the naming rules ask for, never sent"
    )]
    Unspecified,
    /// The cloud holds it; the store has not taken it, or staff have not yet confirmed it where
    /// the store asks for that.
    #[serde(rename = "GUEST_ORDER_STAGE_RECEIVED")]
    Received,
    /// Confirmed, or taken by a store that does not confirm.
    #[serde(rename = "GUEST_ORDER_STAGE_ACCEPTED")]
    Accepted,
    /// A line of it went to the kitchen.
    #[serde(rename = "GUEST_ORDER_STAGE_SENT_TO_KITCHEN")]
    SentToKitchen,
    /// The store refused it at intake, or staff refused it.
    #[serde(rename = "GUEST_ORDER_STAGE_REFUSED")]
    Refused,
}

impl GuestOrderStage {
    /// Whether the stage can change again.
    const fn ended(self) -> bool {
        matches!(self, Self::SentToKitchen | Self::Refused)
    }
}

/// What the guest reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct GuestOrderStatus {
    stage: GuestOrderStage,
    /// The name of the reason staff refused it for, in the guest's language, where the store shows
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// The class of an intake refusal (`FAILED_PRECONDITION`, …), which the page words itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    refusal: Option<String>,
    /// Whether the stage can no longer change.
    ended: bool,
    /// How often the page reads the status where it has no stream, in seconds.
    poll_secs: u32,
}

/// The relay's row for a reference, as the status needs it.
pub trait RelayLookup: Send + Sync + core::fmt::Debug {
    /// The row for `external_reference` on the QR channel at `store`, or `None`.
    ///
    /// # Errors
    ///
    /// What went wrong, if the queue could not be read.
    fn outcome<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        external_reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OrderStatus>, String>>;
}

/// A [`RelayLookup`] over the relay's own queue.
pub struct QueueLookup<Q>(pub Q);

impl<Q> core::fmt::Debug for QueueLookup<Q> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("QueueLookup")
    }
}

impl<Q: OrderQueueStore> RelayLookup for QueueLookup<Q> {
    fn outcome<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        external_reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OrderStatus>, String>> {
        Box::pin(async move {
            self.0
                .outcome(tenant, store, "SALES_CHANNEL_QR", external_reference)
                .await
                .map(|row| row.map(|row| row.status))
                .map_err(|error| error.to_string())
        })
    }
}

/// A [`RelayLookup`] that knows no order: the default where no relay is composed.
#[derive(Debug, Default)]
pub struct NoRelay;

impl RelayLookup for NoRelay {
    fn outcome<'a>(
        &'a self,
        _tenant: TenantId,
        _store: StoreId,
        _external_reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OrderStatus>, String>> {
        Box::pin(async { Ok(None) })
    }
}

/// The stage, and an intake refusal's class, from the relay's row and the order's progress.
fn stage_of(relay: &OrderStatus, progress: Option<&Progress>) -> (GuestOrderStage, Option<String>) {
    let accepted = match relay {
        OrderStatus::Pending => return (GuestOrderStage::Received, None),
        OrderStatus::Reported(StoreOutcome::Rejected { status, .. }) => {
            // An expired order is the store being away (ADR-0348 decision 5), which the page already words.
            let class = if status == store_postgres::ORDER_EXPIRED {
                "UNAVAILABLE".to_owned()
            } else {
                status.to_ascii_uppercase()
            };
            return (GuestOrderStage::Refused, Some(class));
        }
        OrderStatus::Reported(StoreOutcome::Accepted(record)) => record,
    };
    let stage = match progress {
        Some(row) if row.refused.is_some() => GuestOrderStage::Refused,
        Some(row) if row.sent_ms.is_some() => GuestOrderStage::SentToKitchen,
        Some(row) if row.confirmed_ms.is_some() => GuestOrderStage::Accepted,
        _ if accepted.awaiting_staff_confirmation => GuestOrderStage::Received,
        _ => GuestOrderStage::Accepted,
    };
    (stage, None)
}

/// What one follow of one order reads, held for the stream's life.
#[derive(Debug, Clone)]
struct Follow {
    tenant: TenantId,
    store: StoreId,
    /// The relay's key: the token's table, `:`, the guest's reference.
    key: String,
    language: String,
    show_reason: bool,
    poll_secs: u32,
    reasons: Arc<PublishedReasonCodes>,
    relay: Arc<dyn RelayLookup>,
    progress: Arc<dyn ProgressStore>,
}

impl Follow {
    fn new(
        admitted: &Admitted,
        reference: &str,
        lang: Option<&str>,
        state: &super::GuestServices,
    ) -> Self {
        let nodes = admitted.published.nodes.as_ref();
        let qr: PublishedQr = qr_node(Some(nodes));
        let reasons = nodes
            .get("reason_codes")
            .and_then(|node| serde_json::from_value::<PublishedReasonCodes>(node.clone()).ok())
            .filter(|codes| !codes.is_empty())
            .unwrap_or_else(PublishedReasonCodes::framework_default);
        let store_language = nodes
            .get("locale")
            .and_then(|locale| locale.get("display_language"))
            .and_then(serde_json::Value::as_str);
        let language = lang
            .filter(|tag| super::menu::well_formed(tag))
            .or(store_language)
            .unwrap_or("en")
            .to_owned();
        Self {
            tenant: admitted.table.tenant_id,
            store: admitted.table.store_id,
            key: relay_key(admitted.table.table_id, reference),
            language,
            show_reason: qr.status_shows_reason(),
            poll_secs: qr.status_poll_secs(),
            reasons: Arc::new(reasons),
            relay: Arc::clone(&state.relay),
            progress: Arc::clone(&state.progress),
        }
    }

    /// The status now, `Ok(None)` for an order the relay does not hold.
    async fn read(&self) -> Result<Option<GuestOrderStatus>, String> {
        let Some(relay) = self
            .relay
            .outcome(self.tenant, self.store, &self.key)
            .await?
        else {
            return Ok(None);
        };
        let order_id = match &relay {
            OrderStatus::Reported(StoreOutcome::Accepted(record)) => {
                record.order_id.parse::<OrderId>().ok()
            }
            OrderStatus::Pending | OrderStatus::Reported(StoreOutcome::Rejected { .. }) => None,
        };
        let progress = match order_id {
            Some(order_id) => {
                self.progress
                    .read(self.tenant, self.store, order_id)
                    .await?
            }
            None => None,
        };
        let (stage, refusal) = stage_of(&relay, progress.as_ref());
        let reason = progress
            .as_ref()
            .and_then(|row| row.refused)
            .filter(|_| self.show_reason && stage == GuestOrderStage::Refused)
            .and_then(|id| self.reasons.find(id))
            .map(|code| code.localized_name(&self.language).as_str().to_owned());
        Ok(Some(GuestOrderStatus {
            stage,
            reason,
            refusal,
            ended: stage.ended(),
            poll_secs: self.poll_secs,
        }))
    }
}

/// The relay's key for a guest's reference at a table, as the send made it.
fn relay_key(table: TableId, reference: &str) -> String {
    format!("{table}:{reference}")
}

/// The answer for an order the relay does not hold, or a reference no page could have sent.
fn unknown_order() -> Response {
    api_error(ErrorStatus::NotFound, "no such order from this table")
}

/// Whether `reference` is one the send accepts: 1 to 101 bytes.
const fn reference_shaped(reference: &str) -> bool {
    !reference.is_empty() && reference.len() <= super::MAX_GUEST_REFERENCE_BYTES
}

/// `GET /v1/qr/order_status`: the order's stage, once.
pub(super) async fn read_order_status<X, T, C>(
    State(state): State<QrState<X, T, C>>,
    headers: HeaderMap,
    Query(query): Query<StatusQuery>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let token = table_token(&headers);
    varies_on_token(read_order_status_for(&state, token, &query).await)
}

/// [`read_order_status`] for the token the request carries.
async fn read_order_status_for<X, T, C>(
    state: &QrState<X, T, C>,
    token: &str,
    query: &StatusQuery,
) -> Response
where
    T: ConfigTreeStore + Sync,
    C: ClockSource,
{
    if !reference_shaped(&query.reference) {
        return unknown_order();
    }
    let admitted = match admit_read(state, token).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused,
    };
    let follow = Follow::new(
        &admitted,
        &query.reference,
        query.lang.as_deref(),
        &state.services,
    );
    match follow.read().await {
        Ok(Some(status)) => {
            let mut response = axum::Json(status).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Ok(None) => unknown_order(),
        Err(error) => {
            tracing::warn!(store = %follow.store, %error, "a guest order's status could not be read");
            api_error(
                ErrorStatus::Unavailable,
                "the order's status cannot be read right now",
            )
        }
    }
}

/// The streams one replica holds, per store and in all.
#[derive(Debug)]
pub(crate) struct StreamSlots {
    max_total: usize,
    held: Mutex<(usize, HashMap<StoreId, u32>)>,
}

/// A held stream: its slot is given back when it ends.
#[derive(Debug)]
struct Slot {
    slots: Arc<StreamSlots>,
    store: StoreId,
}

impl StreamSlots {
    /// At most `max_total` streams in all; `0` holds none.
    #[must_use]
    pub(crate) fn new(max_total: usize) -> Self {
        Self {
            max_total,
            held: Mutex::new((0, HashMap::new())),
        }
    }

    /// A slot for `store`, or `None` past `per_store` for it or past the total.
    fn take(self: &Arc<Self>, store: StoreId, per_store: u32) -> Option<Slot> {
        let mut held = self.held.lock().ok()?;
        let (total, stores) = &mut *held;
        let at_store = stores.get(&store).copied().unwrap_or(0);
        if *total >= self.max_total || at_store >= per_store {
            return None;
        }
        *total += 1;
        stores.insert(store, at_store + 1);
        Some(Slot {
            slots: Arc::clone(self),
            store,
        })
    }

    /// How many streams are held in all.
    #[cfg(test)]
    pub(crate) fn total(&self) -> usize {
        self.held.lock().map_or(0, |held| held.0)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut held) = self.slots.held.lock() {
            let (total, stores) = &mut *held;
            *total = total.saturating_sub(1);
            if let Some(count) = stores.get_mut(&self.store) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    stores.remove(&self.store);
                }
            }
        }
    }
}

/// A server-sent-events body fed by a bounded channel: it ends when the writer does.
#[derive(Debug)]
pub(crate) struct EventBody(mpsc::Receiver<Bytes>);

impl EventBody {
    /// A body of what `events` receives.
    pub(crate) const fn new(events: mpsc::Receiver<Bytes>) -> Self {
        Self(events)
    }
}

impl hyper::body::Body for EventBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(context)
            .map(|next| next.map(|bytes| Ok(Frame::data(bytes))))
    }
}

/// One `status` event.
fn status_event(status: &GuestOrderStatus) -> Bytes {
    let data = serde_json::to_string(status).unwrap_or_default();
    Bytes::from(format!("event: status\ndata: {data}\n\n"))
}

/// `GET /v1/qr/order_status/stream`: the order's stage as server-sent events.
pub(super) async fn stream_order_status<X, T, C>(
    State(state): State<QrState<X, T, C>>,
    Query(token): Query<StreamToken>,
    Query(query): Query<StatusQuery>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if !reference_shaped(&query.reference) {
        return unknown_order();
    }
    let admitted = match admit_read(&state, &token.table_token).await {
        Ok(admitted) => admitted,
        Err(refused) => return refused,
    };
    let qr = qr_node(Some(&admitted.published.nodes));
    let follow = Follow::new(
        &admitted,
        &query.reference,
        query.lang.as_deref(),
        &state.services,
    );
    let first = match follow.read().await {
        Ok(Some(status)) => status,
        Ok(None) => return unknown_order(),
        Err(error) => {
            tracing::warn!(store = %follow.store, %error, "a guest order's status could not be read");
            return api_error(
                ErrorStatus::Unavailable,
                "the order's status cannot be read right now",
            );
        }
    };
    let Some(slot) = state
        .stream_slots
        .take(follow.store, qr.status_streams_per_store())
    else {
        return busy(follow.poll_secs);
    };
    let (sender, receiver) = mpsc::channel(STREAM_BUFFER);
    let idle = Duration::from_secs(u64::from(qr.status_stream_idle_secs()));
    tokio::spawn(feed(follow, first, sender, slot, idle));
    let mut response = Response::new(Body::new(EventBody::new(receiver)));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // A proxy that buffers would hold every event back until the stream ended.
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

/// The `429` past a bound, telling the page when to read instead.
fn busy(poll_secs: u32) -> Response {
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        axum::Json(serde_json::json!({
            "error": {
                "code": 429,
                "status": "RESOURCE_EXHAUSTED",
                "message": "too many order status streams; read the status instead",
            },
            "retry_secs": poll_secs,
        })),
    )
        .into_response();
    if let Ok(value) = HeaderValue::from_str(&poll_secs.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

/// Writes the stream: the first status, then each change, a keep-alive comment on every quiet
/// read, and the end at a final stage, after `idle` with no change, or when the reader goes.
async fn feed(
    follow: Follow,
    first: GuestOrderStatus,
    sender: mpsc::Sender<Bytes>,
    slot: Slot,
    idle: Duration,
) {
    let _held = slot;
    let poll = Duration::from_secs(u64::from(follow.poll_secs.max(1)));
    let mut last = first;
    if sender.send(status_event(&last)).await.is_err() || last.ended {
        return;
    }
    let mut quiet = Duration::ZERO;
    while quiet < idle {
        tokio::time::sleep(poll).await;
        quiet += poll;
        let next = match follow.read().await {
            Ok(Some(next)) => next,
            Ok(None) => return,
            // A failed read is a quiet one: the next read tries again.
            Err(error) => {
                tracing::warn!(store = %follow.store, %error, "a guest order's status could not be read");
                last.clone()
            }
        };
        let event = if next == last {
            Bytes::from_static(b": still here\n\n")
        } else {
            quiet = Duration::ZERO;
            last = next;
            status_event(&last)
        };
        if sender.send(event).await.is_err() || last.ended {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
