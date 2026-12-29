// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Kitchen-display routes: bump a ticket (mark lines prepared) — P6 residual / #44 — and bring one
//! back ([ADR-0364](../../../../docs/adr/0364-a-bumped-ticket-comes-back-for-a-minute.md)).
//!
//! A bump was UI-local: each KDS held its own "done" set, so a second screen never agreed. This route
//! records the durable `kitchen.ticket.bumped` event and fans it out, so every KDS folds the same
//! truth. A bump is orthogonal to a line's order state, so it is not a state-machine command; the edge
//! writes the event and marks its projection.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, State};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use pos_core::decision::Actor;
use pos_proto::ids::{OrderId, OrderLineId, StationId};
use pos_proto::time::Timestamp;

use crate::app::{BumpView, Edge, RecallView};
use crate::http::{bad_request, error_response, parse_ulid};
use pos_edge_app::store::EdgeStore;

/// A bump as a KDS asks for it: the order, the station, and the lines it made.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct BumpRequest {
    order_id: String,
    station_id: String,
    order_line_ids: Vec<String>,
}

/// What a bump returns: the order, station, and the lines now marked prepared.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct BumpResponse {
    order_id: String,
    station_id: String,
    order_line_ids: Vec<String>,
}

impl From<BumpView> for BumpResponse {
    fn from(view: BumpView) -> Self {
        Self {
            order_id: view.order_id.to_string(),
            station_id: view.station_id.to_string(),
            order_line_ids: view
                .order_line_ids
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }
}

/// A ticket's ids as a KDS names them, or what is wrong with them.
fn ticket_ids(
    order_id: &str,
    station_id: &str,
    order_line_ids: &[String],
) -> Result<(OrderId, StationId, Vec<OrderLineId>), &'static str> {
    let order_id = parse_ulid(order_id)
        .map(OrderId::new)
        .ok_or("an order id is a ULID")?;
    let station_id = parse_ulid(station_id)
        .map(StationId::new)
        .ok_or("a station id is a ULID")?;
    let order_line_ids = order_line_ids
        .iter()
        .map(|id| parse_ulid(id).map(OrderLineId::new))
        .collect::<Option<_>>()
        .ok_or("an order line id is a ULID")?;
    Ok((order_id, station_id, order_line_ids))
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/kds/bump",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.ticket.bump"))),
    request_body(
        content = BumpRequest, description = "`order_id`, `station_id`, and the `order_line_ids` the station made",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = BumpResponse, description = "Bumped: the order, the station, and the lines now marked prepared"),
        (status = 400, description = "An id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "kitchen",
))]
/// `POST /api/kds/bump` — a station marks a ticket's lines prepared.
pub(crate) async fn bump_ticket<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    answers: Option<Extension<crate::delivery_answers::DeliveryAnswers>>,
    Json(request): Json<BumpRequest>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let (order_id, station_id, order_line_ids) = match ticket_ids(
        &request.order_id,
        &request.station_id,
        &request.order_line_ids,
    ) {
        Ok(ids) => ids,
        Err(what) => return bad_request(what),
    };
    // A delivery order is ready for its vendor's rider once this bump makes its last line
    // (ADR-0215 decision 4): told once, when the order turns made, not on every later bump nor when
    // a recalled ticket is made again (ADR-0364 decision 10).
    let made_before = edge.order_made(order_id);
    match edge
        .bump_ticket(actor, order_id, station_id, order_line_ids)
        .await
    {
        Ok(view) => {
            if !made_before && edge.order_made(order_id) && !edge.vendor_told_ready(order_id) {
                crate::delivery_slips::made(
                    answers.as_ref().map(|Extension(answers)| answers),
                    &edge,
                    order_id,
                );
            }
            Json(BumpResponse::from(view)).into_response()
        }
        Err(error) => error_response(&error),
    }
}

/// A recall as a KDS asks for it: the lines of one entry on its strip, and the bump it undoes.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct RecallRequest {
    order_id: String,
    /// The station for a line fired to none; every other line comes back to its own.
    station_id: String,
    order_line_ids: Vec<String>,
    /// The `bumped_time` the entry showed. A line under another bump by now is left as it is.
    bumped_time: String,
}

/// What a recall returns: the order, and the lines it named.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct RecallResponse {
    order_id: String,
    order_line_ids: Vec<String>,
}

impl From<RecallView> for RecallResponse {
    fn from(view: RecallView) -> Self {
        Self {
            order_id: view.order_id.to_string(),
            order_line_ids: view
                .order_line_ids
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/kds/recall",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.ticket.bump"))),
    request_body(
        content = RecallRequest, description = "`order_id`, `station_id`, the `order_line_ids` to bring back, and the \
                                                `bumped_time` of the bump being undone",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = RecallResponse, description = "Done: none of the lines is still under that bump. Answered the same where \
                                      another board brought them back first"),
        (status = 400, description = "An id is not a ULID, or the time is not an RFC 3339 instant"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the store's time to recall a bump has passed, or the order has left the \
                                      kitchen boards (`RECALL_TOO_LATE`), or the person lacks the permission. \
                                      `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "kitchen",
))]
/// `POST /api/kds/recall` — brings back a ticket bumped a moment ago (ADR-0364).
pub(crate) async fn recall_ticket<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Json(request): Json<RecallRequest>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let (order_id, station_id, order_line_ids) = match ticket_ids(
        &request.order_id,
        &request.station_id,
        &request.order_line_ids,
    ) {
        Ok(ids) => ids,
        Err(what) => return bad_request(what),
    };
    let Ok(bumped_time) = serde_json::from_value::<Timestamp>(request.bumped_time.into()) else {
        return bad_request("a bump's time is an RFC 3339 instant");
    };
    match edge
        .recall_ticket(actor, order_id, station_id, order_line_ids, bumped_time)
        .await
    {
        Ok(view) => Json(RecallResponse::from(view)).into_response(),
        Err(error) => error_response(&error),
    }
}
