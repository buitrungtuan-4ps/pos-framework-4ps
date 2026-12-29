// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Public order intake — `POST /v1/orders` over the `OrderIn` port
//! ([ADR-0056](../../../docs/adr/0056-public-order-intake.md)).
//!
//! The shared entry the marketplaces, the QR ordering module
//! ([ADR-0012](../../../docs/adr/0012-qr-ordering-via-cloud.md)) and external integrators all reuse.
//! `OrderIn` is a driving port ([ADR-0026](../../../docs/adr/0026-port-shapes.md) §5): the store's
//! edge implements it (it reprices, routes to the kitchen, and accepts offline), and this endpoint is
//! a caller. In the binary the `OrderIn` it holds is the cloud→store relay; in tests it is
//! `FakeIntake`.
//!
//! # Two things the endpoint supplies that the port does not
//!
//! The port keys idempotency on `(sales_channel, external_reference)` and carries a `store_id` but no
//! tenant. A `/v1` key is tenant-scoped ([ADR-0037](../../../docs/adr/0037-api-keys.md)), so the
//! handler binds the two through [`StoreDirectory`] before submitting — a store the caller's tenant
//! does not own is a generic `404`, no oracle. And because `pos-proto` carries no `utoipa`, the wire
//! shape is an explicit [`OrderRequest`]/[`OrderResponse`] pair rather than the domain types.

use core::future::Future;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use pos_ports::PortError;
use pos_ports::order_in::{
    ExternalReference, InboundOrder, InboundOrderLine, OrderAcceptance, OrderIn,
};
use pos_proto::determinism::ClockSource;
use pos_proto::error::ErrorStatus;
use pos_proto::ids::{MenuItemId, StoreId, TableId, TenantId};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::GuestNote;
use pos_proto::{Open, Quantity, SalesChannel, Timestamp};

use crate::auth::apikey::{ApiKeyStore, Grant, Scope};
use crate::auth::bearer::{authenticate, require_scope};
use crate::auth::rate_limit::SlidingRateLimiter;
use crate::http::{api_error, api_error_with_details, too_many_requests};
use crate::relay::{LookUpQuery, OrderRefused, parse_look_up};

/// Maps a request's store to the tenant that owns it, so the endpoint can refuse a cross-tenant
/// submission ([ADR-0056](../../../docs/adr/0056-public-order-intake.md)).
///
/// Backed by the config tree — which already holds the Tenant→Brand→Store hierarchy — in the binary,
/// and a fake in tests.
pub trait StoreDirectory: Send + Sync {
    /// The tenant that owns `store_id`, or `None` if no store by that id is known.
    ///
    /// # Errors
    ///
    /// [`PortError`] if the directory itself could not be read — distinct from an unknown store, which
    /// is `Ok(None)`.
    fn tenant_of(
        &self,
        store_id: StoreId,
    ) -> impl Future<Output = Result<Option<TenantId>, PortError>> + Send;
}

/// An amount of money on the wire: `{"currency_code": "VND", "amount_minor": 150000}`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub(crate) struct MoneyDto {
    currency_code: String,
    amount_minor: i64,
}

/// One requested line.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub(crate) struct OrderLineRequest {
    menu_item_id: String,
    quantity_milli: i64,
    #[serde(default)]
    modifier_menu_item_ids: Vec<String>,
    #[serde(default)]
    quoted_unit_price: Option<MoneyDto>,
    #[serde(default)]
    note: Option<String>,
}

impl OrderLineRequest {
    /// Refuses a line a guest at a table could not have meant
    /// ([ADR-0224](../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 2):
    /// a quantity that is not 1 to 99 whole items, more than [`MAX_GUEST_MODIFIERS`] modifiers,
    /// or a note, which is free text a guest could put personal data in and the page never asks.
    pub(crate) fn guest_shaped(&self) -> Result<(), &'static str> {
        if !(1_000..=99_000).contains(&self.quantity_milli) || self.quantity_milli % 1_000 != 0 {
            return Err("quantity_milli must be 1 to 99 whole items");
        }
        if self.modifier_menu_item_ids.len() > MAX_GUEST_MODIFIERS {
            return Err("a line names too many modifiers");
        }
        if self.note.is_some() {
            return Err("a guest's line carries no note");
        }
        Ok(())
    }
}

/// The most modifiers one guest line may name.
pub(crate) const MAX_GUEST_MODIFIERS: usize = 16;

/// An order arriving through the public API.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub(crate) struct OrderRequest {
    external_reference: String,
    sales_channel: String,
    store_id: String,
    #[serde(default)]
    table_id: Option<String>,
    lines: Vec<OrderLineRequest>,
    placed_at_ms: i64,
}

/// What became of a submitted order.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub(crate) struct OrderResponse {
    order_id: String,
    created: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    queue_number: Option<u32>,
    total: MoneyDto,
    repriced: bool,
    awaiting_staff_confirmation: bool,
}

/// The collaborators the intake route composes: the [`OrderIn`] it relays to, the [`ApiKeyStore`] and
/// [`ClockSource`] that authenticate the bearer key, and the [`StoreDirectory`] that binds the store
/// to a tenant.
pub(crate) struct OrdersState<X, K, C, D> {
    intake: X,
    keys: K,
    clock: C,
    directory: D,
    /// The per-tenant intake limiter (roadmap **Q5**), shared with the rest of the process through
    /// [`crate::http::CloudApp::orders_rate_limiter`].
    limiter: SlidingRateLimiter,
}

impl<X: Clone, K: Clone, C: Clone, D: Clone> Clone for OrdersState<X, K, C, D> {
    fn clone(&self) -> Self {
        Self {
            intake: self.intake.clone(),
            keys: self.keys.clone(),
            clock: self.clock.clone(),
            directory: self.directory.clone(),
            limiter: self.limiter.clone(),
        }
    }
}

/// Charges one call against the caller's tenant budget, or refuses with a `429` (roadmap **Q5**).
///
/// After authentication and the scope check, so the key is the **proven** tenant rather than a
/// caller-supplied string, and so an unauthenticated flood is turned away by the cheaper check
/// first. Both the submit and the look-up spend from the same budget: the look-up is the resolution
/// path a caller retries when a submit times out, so exempting it would leave the loop that most
/// needs bounding unbounded.
/// `Some(refusal)` when the tenant is over budget, `None` when the call may proceed. An `Option`
/// rather than a `Result` because a `Response` is a large `Err` to carry, and "maybe a refusal" is
/// what this actually is.
fn refuse_over_budget<X, K, C, D>(
    state: &OrdersState<X, K, C, D>,
    grant: &Grant,
) -> Option<Response>
where
    C: ClockSource,
{
    let keys = [format!("tenant:{}", grant.tenant())];
    state
        .limiter
        .check_and_record(&keys, state.clock.now())
        .err()
        .map(|retry_after_secs| {
            too_many_requests(
                "too many order-intake calls for this tenant; try again later",
                retry_after_secs,
            )
        })
}

/// Builds the public order-intake sub-router: `POST /v1/orders`.
///
/// Carries its own state and is merged into the app router, so the `CloudApp` generics do not grow
/// (the same shape the device, activation, and translation sub-routers take).
pub fn orders_router<X, K, C, D>(
    intake: X,
    keys: K,
    clock: C,
    directory: D,
    limiter: SlidingRateLimiter,
) -> Router
where
    X: OrderIn + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    D: StoreDirectory + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/v1/orders",
            post(submit_order::<X, K, C, D>).get(look_up_order::<X, K, C, D>),
        )
        .with_state(OrdersState {
            intake,
            keys,
            clock,
            directory,
            limiter,
        })
}

/// `POST /v1/orders` — authenticate, bind the store to the caller's tenant, and submit.
#[utoipa::path(
    post,
    path = "/v1/orders",
    request_body = OrderRequest,
    security(("api_key" = ["place_orders"])),
    responses(
        (status = 201, description = "The order was created", body = OrderResponse),
        (status = 200, description = "An idempotent repeat of an already-submitted order", body = OrderResponse),
        (status = 400, description = "A field is malformed"),
        (status = 401, description = "The API key is missing, malformed, or invalid"),
        (status = 403, description = "The API key lacks the place_orders scope"),
        (status = 404, description = "No such store within the caller's tenant"),
        (status = 409, description = "The store refused the order, or it expired before the store was \
                                      handed it: `details` name `ORDER_REFUSED` or `ORDER_EXPIRED`. The \
                                      same reference sent again gets the same answer"),
        (status = 503, description = "The store did not confirm in time; retry the look-up"),
    ),
    tag = "orders",
)]
pub(crate) async fn submit_order<X, K, C, D>(
    State(state): State<OrdersState<X, K, C, D>>,
    headers: HeaderMap,
    Json(request): Json<OrderRequest>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    D: StoreDirectory + Clone + Send + Sync + 'static,
{
    // Identity, then authorisation, then the resource — the order the whole `/v1` surface takes.
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::PlaceOrders) {
        return forbidden.into_response();
    }
    if let Some(refusal) = refuse_over_budget(&state, &grant) {
        return refusal;
    }

    let order = match to_inbound_order(&request) {
        Ok(order) => order,
        Err(reason) => return bad_request(reason),
    };

    // The isolation boundary: the store must belong to the key's tenant. Unknown and not-yours
    // collapse to one `404`, so a prober cannot map another tenant's stores.
    match state.directory.tenant_of(order.store_id).await {
        Ok(Some(owner)) if owner == grant.tenant() => {}
        Ok(_) => return api_error(ErrorStatus::NotFound, "no such store"),
        Err(_error) => {
            return api_error(
                ErrorStatus::Unavailable,
                "the store directory is unavailable",
            );
        }
    }

    match state.intake.submit(&order).await {
        Ok(acceptance) => order_response(&acceptance),
        Err(error) => intake_error(&error),
    }
}

/// Maps the wire request to an [`InboundOrder`], or the reason its first malformed field is a `400`.
///
/// The error is a `&'static str` rather than a built [`Response`], so a bad field does not carry a
/// kilobyte-sized `Err` variant through every call (`clippy::result_large_err`); the handler turns the
/// reason into the response.
fn to_inbound_order(request: &OrderRequest) -> Result<InboundOrder, &'static str> {
    let external_reference = ExternalReference::parse(&request.external_reference)
        .map_err(|_ignored| "external_reference must be non-empty and at most 128 bytes")?;
    let store_id = request
        .store_id
        .parse::<StoreId>()
        .map_err(|_ignored| "store_id must be a ULID")?;
    let table_id = match &request.table_id {
        Some(text) => Some(
            text.parse::<TableId>()
                .map_err(|_ignored| "table_id must be a ULID")?,
        ),
        None => None,
    };
    let placed_at = Timestamp::from_milliseconds_since_epoch(request.placed_at_ms)
        .map_err(|_ignored| "placed_at_ms is out of range")?;

    let mut lines = Vec::with_capacity(request.lines.len());
    for line in &request.lines {
        lines.push(to_inbound_line(line)?);
    }

    Ok(InboundOrder {
        external_reference,
        // The wire token is tolerated as an open enum: an unrecognised channel deserialises rather
        // than failing, exactly as the envelope does elsewhere.
        sales_channel: Open::<SalesChannel>::parse(&request.sales_channel),
        store_id,
        table_id,
        // The buyer side-table id is not part of the public submission shape yet; a corporate buyer
        // (P10) attaches it downstream.
        subject_id: None,
        vendor_id: None,
        lines,
        placed_at,
    })
}

/// Maps one wire line to an [`InboundOrderLine`], or the reason it is a `400`.
pub(crate) fn to_inbound_line(line: &OrderLineRequest) -> Result<InboundOrderLine, &'static str> {
    let menu_item_id = line
        .menu_item_id
        .parse::<MenuItemId>()
        .map_err(|_ignored| "menu_item_id must be a ULID")?;
    let mut modifier_menu_item_ids = Vec::with_capacity(line.modifier_menu_item_ids.len());
    for modifier in &line.modifier_menu_item_ids {
        modifier_menu_item_ids.push(
            modifier
                .parse::<MenuItemId>()
                .map_err(|_ignored| "a modifier id must be a ULID")?,
        );
    }
    let quoted_unit_price = match &line.quoted_unit_price {
        Some(money) => Some(to_money(money)?),
        None => None,
    };
    Ok(InboundOrderLine {
        menu_item_id,
        quantity: Quantity::from_milli(line.quantity_milli),
        modifier_menu_item_ids,
        quoted_unit_price,
        // Free text stays at the store and never enters the event log — that is what `GuestNote` is.
        note: line.note.clone().map(GuestNote::new),
    })
}

/// Maps a wire money value to [`Money`], or the reason a malformed currency code is a `400`.
fn to_money(money: &MoneyDto) -> Result<Money, &'static str> {
    let currency_code = CurrencyCode::parse(&money.currency_code)
        .map_err(|_ignored| "currency_code must be three uppercase letters")?;
    Ok(Money {
        currency_code,
        amount_minor: money.amount_minor,
    })
}

/// The wire body of an [`OrderAcceptance`].
pub(crate) fn order_body(acceptance: &OrderAcceptance) -> OrderResponse {
    OrderResponse {
        order_id: acceptance.order_id.to_string(),
        created: acceptance.created,
        queue_number: acceptance.queue_number,
        total: MoneyDto {
            currency_code: acceptance.total.currency_code.as_str().to_owned(),
            amount_minor: acceptance.total.amount_minor,
        },
        repriced: acceptance.repriced,
        awaiting_staff_confirmation: acceptance.awaiting_staff_confirmation,
    }
}

/// Renders an [`OrderAcceptance`] from `submit`: `201` when this call created the order, `200` for an
/// idempotent repeat.
pub(crate) fn order_response(acceptance: &OrderAcceptance) -> Response {
    let status = if acceptance.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    (status, Json(order_body(acceptance))).into_response()
}

/// `GET /v1/orders?store_id=&sales_channel=&external_reference=` — the resolution path for a caller
/// whose `submit` timed out ([ADR-0061](../../../docs/adr/0061-order-relay.md)): look up what a
/// reference produced rather than resubmit. Same tenant binding as `submit`; `404` while the store
/// has not yet answered, or for an unknown reference, and `409` for a refused order (ADR-0377).
#[utoipa::path(
    get,
    path = "/v1/orders",
    params(
        ("store_id" = String, Query, description = "The store's 26-character ULID"),
        ("sales_channel" = String, Query, description = "The channel wire token, e.g. SALES_CHANNEL_QR"),
        ("external_reference" = String, Query, description = "The caller's idempotency reference"),
    ),
    security(("api_key" = ["place_orders"])),
    responses(
        (status = 200, description = "The order as the store confirmed it", body = OrderResponse),
        (status = 400, description = "A query parameter is missing or malformed"),
        (status = 401, description = "The API key is missing, malformed, or invalid"),
        (status = 403, description = "The API key lacks the place_orders scope"),
        (status = 404, description = "No such store or order, or the store has not answered the order yet"),
        (status = 409, description = "The order was refused, for good: `details` name `ORDER_EXPIRED` when \
                                      the store was not handed it in time, or `ORDER_REFUSED` when the \
                                      store refused it. A new order takes a new reference"),
        (status = 503, description = "The intake is unreachable"),
    ),
    tag = "orders",
)]
pub(crate) async fn look_up_order<X, K, C, D>(
    State(state): State<OrdersState<X, K, C, D>>,
    headers: HeaderMap,
    Query(query): Query<LookUpQuery>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    D: StoreDirectory + Clone + Send + Sync + 'static,
{
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::PlaceOrders) {
        return forbidden.into_response();
    }
    if let Some(refusal) = refuse_over_budget(&state, &grant) {
        return refusal;
    }
    let (store_id, sales_channel, external_reference) = match parse_look_up(&query) {
        Ok(parts) => parts,
        Err(reason) => return bad_request(reason),
    };
    match state.directory.tenant_of(store_id).await {
        Ok(Some(owner)) if owner == grant.tenant() => {}
        Ok(_) => return api_error(ErrorStatus::NotFound, "no such store"),
        Err(_error) => {
            return api_error(
                ErrorStatus::Unavailable,
                "the store directory is unavailable",
            );
        }
    }
    match state
        .intake
        .look_up(store_id, sales_channel, &external_reference)
        .await
    {
        Ok(Some(acceptance)) => (StatusCode::OK, Json(order_body(&acceptance))).into_response(),
        Ok(None) => api_error(ErrorStatus::NotFound, "no such order"),
        Err(error) => intake_error(&error),
    }
}

/// Maps a submission [`PortError`] to the status the endpoint answers with.
/// A refusal the queue recorded is named in `details` (ADR-0377 decision 7).
pub(crate) fn intake_error(error: &PortError) -> Response {
    match OrderRefused::in_error(error) {
        Some(refused) => api_error_with_details(
            error.status(),
            error.to_string(),
            &[("external_reference", refused.reason())],
        ),
        None => api_error(error.status(), error.to_string()),
    }
}

/// A `400` carrying a one-line reason, in the envelope `/v1` documents.
fn bad_request(reason: &'static str) -> Response {
    api_error(ErrorStatus::InvalidArgument, reason)
}
