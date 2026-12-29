// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What is open right now: `GET /api/orders/live`.
//!
//! Every other read a device makes at boot describes what the store *sells* — the floor plan, the
//! price book, the button plan, the money settings. None of them describes what the store is in the
//! middle of. A device learns that from the fan-out, and the fan-out carries what happens next, so
//! a till that reloaded, a tablet that woke from sleep and a kitchen display switched on mid-service
//! all drew an empty order and an empty board while the food existed.
//!
//! This is the read that answers them, and one read rather than three: it is keyed on the order,
//! carries the table when there is one, and carries every line with the id a fire, a void or a bump
//! is addressed to. The floor's orders and the counter's both appear — the kitchen works from both,
//! and a counter order sits on no table ([ADR-0093](../../../../docs/adr/0093-bill-keyed-on-order.md)).
//!
//! It is distinct from `GET /api/orders/open`, which is the cashier's list: that one is counter
//! orders only, carries the queue number staff shouted and the money owed, and deliberately leaves
//! the floor out so nobody charges one meal from two screens. This one is a device's memory.
//!
//! `GET /api/orders/kitchen` is the kitchen's version of the same read
//! ([ADR-0161](../../../../docs/adr/0161-a-paid-order-without-a-table-stays-on-the-kitchen-board-until-it-is-done.md)):
//! every open order, plus each paid order without a table whose food the kitchen has not bumped yet,
//! fired on the current business day. A counter order is paid before it is cooked, so the live read
//! alone left a board that reloaded after the payment without the ticket.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use pos_proto::WireEnum;
use pos_proto::menu::{ComboComponentShare, ModifierChoice};
use pos_proto::money::Money;
use pos_proto::quantity::Quantity;
use pos_proto::time::Timestamp;

use crate::app::Edge;
use pos_edge_app::store::EdgeStore;

/// One line of an open order, with everything a screen needs to draw it and act on it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct LiveLineResponse {
    /// The id a fire, a void or a bump is addressed to.
    order_line_id: String,
    /// The item it sells. What a device that reloaded reads where it would have read the add's
    /// event: whether the line is a combo, and so whether one of its dishes can be voided (ADR-0295).
    menu_item_id: String,
    display_name: String,
    quantity: Quantity,
    /// The extended total captured when the line was added — the figure the guest was quoted.
    line_total: Money,
    /// `ORDER_LINE_STATE_ADDED`, `_FIRED`, `_VOIDED`.
    state: String,
    /// Whether a station has marked it prepared. Orthogonal to `state`: a fired line is still fired
    /// once it is made, and this is what stops a kitchen display re-showing a ticket it has bumped.
    bumped: bool,
    /// When it was bumped, by the store server's clock, which a recall of it names (ADR-0364).
    /// Absent while it is not bumped.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    bumped_time: Option<Timestamp>,
    /// When the line went to the kitchen. Absent while it is still on the pad, and omitted from the
    /// wire when absent, the way every other optional field on this route is.
    ///
    /// The one number a kitchen board is for: which of eight tickets has been waiting longest. Taken
    /// from the firing event's envelope rather than from any clock a screen owns, so a board that
    /// reloads mid-service still counts from when the food was actually ordered — and two boards
    /// side by side agree.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    fired_time: Option<Timestamp>,
    /// The modifiers chosen for the line (ADR-0127), as ids — the caller names them from the price
    /// book it already holds. Always present, empty for a line that carries none, so a reader never
    /// has to tell "no modifiers" apart from "an older edge that did not say".
    modifier_menu_item_ids: Vec<String>,
    /// The options as a tree, each under the item or the option it was chosen for (`parent_index`),
    /// with its group, quantity, published price and the name it had when the line was added
    /// ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 10). Omitted when empty: a line sent with the flat list only, or recorded before.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modifier_choices: Vec<ModifierChoice>,
    /// The seat the line was ordered for, absent for the table's. Omitted from the wire when absent,
    /// the way every other optional field on this route is: a `seat` of zero is not "no seat", and a
    /// null would be a second spelling of the same nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    seat: Option<u16>,
    /// The course the line goes out on, absent for a line on none (ADR-0130). Omitted when absent,
    /// for the reason `seat` is.
    ///
    /// Without it a till that reloaded mid-service drew every line uncoursed, so the course controls
    /// offered to send starters the screen no longer knew were starters — the same loss `seat` was
    /// added here to stop, one field over.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    course_id: Option<String>,
    /// The station the line was fired to, absent while it is still on the pad. Omitted when absent,
    /// for the reason `seat` is. What a kitchen board filters on, so a bar screen that reloads shows
    /// the bar's tickets and not the grill's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    station_id: Option<String>,
    /// Whether a guest note was written for the line. Always present, because `true` with no `note`
    /// is a note the edge lost to a restart, which a screen must say rather than hide (ADR-0157).
    note_present: bool,
    /// The guest's note while the edge holds it. Omitted when absent, for the reason `seat` is.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    note: Option<String>,
    /// For a combo, each dish still on the line with its share of the line's total now
    /// ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)),
    /// in the order `POST /api/lines/{id}/components/void` counts `component_index` in. A voided
    /// dish leaves the list as it leaves `modifier_choices`, so the index of a dish listed here is
    /// the one to send. The shares sum to `line_total`. Omitted for every other line, and on a line
    /// an older edge recorded before combos.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    component_shares: Vec<ComponentShareResponse>,
}

/// One dish of a combo line and its share of the line's total now (ADR-0295).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct ComponentShareResponse {
    /// The dish's item.
    menu_item_id: String,
    /// The slot it was chosen in. Omitted for a choice recorded without its group.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    modifier_group_id: Option<String>,
    /// How many of it, per one combo.
    quantity: u16,
    /// What its own options charge, for the whole line, inside `allocated_amount`.
    extras_amount: Money,
    /// Its share of the line's total now, extras included.
    allocated_amount: Money,
}

impl ComponentShareResponse {
    /// One recorded share as the screens read it.
    fn from_share(share: &ComboComponentShare) -> Self {
        Self {
            menu_item_id: share.menu_item_id.to_string(),
            modifier_group_id: share.modifier_group_id.map(|id| id.to_string()),
            quantity: share.quantity,
            extras_amount: share.extras_amount,
            allocated_amount: share.allocated_amount,
        }
    }
}

/// One open order.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct LiveOrderResponse {
    order_id: String,
    /// The table it sits on. Absent for a counter order, which has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    table_id: Option<String>,
    /// A bill already open on it, so a device that reloads on the payment screen settles **that**
    /// bill rather than asking for a second one the domain would refuse.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    bill_id: Option<String>,
    /// Every bill still open on it, oldest first: one for an ordinary table, one per unpaid part
    /// once its bill has been split (ADR-0128). `bill_id` names only the newest, so a device that
    /// reloads mid-split finds the other parts here. Always present, empty when nothing is open.
    open_bill_ids: Vec<String>,
    /// The channel it was opened on, a `SALES_CHANNEL_*` token: the counter shows a walk-in the book
    /// of its channel, and whether the guest eats in or takes away (ADR-0160 decision 2). Absent for
    /// an order the edge cannot name a channel for.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    sales_channel: Option<&'static str>,
    /// How many guests it was opened for. Omitted when whoever opened it gave no count, which a
    /// till reads as a count not given: a flow's guest-count step (ADR-0192) is then not done, as
    /// the edge sees it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    guest_count: Option<u16>,
    /// What the store calls the delivery vendor the order came through, for the kitchen's badge
    /// (ADR-0248 decision 5). Absent for any other order.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    vendor_name: Option<String>,
    /// `true` when that vendor was told the order was ready and the kitchen then brought its ticket
    /// back, so a rider may be on the way (ADR-0364). Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    told_ready: Option<bool>,
    lines: Vec<LiveLineResponse>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/orders/live",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the open orders a till or a kitchen board rebuilds from"))),
    responses(
        (status = 200, body = Vec<LiveOrderResponse>, description = "Every open order, floor and counter, with its table, open bills and \
                                      channel where it has them, and every line with the id a fire, a void \
                                      or a bump is addressed to"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "orders",
))]
/// `GET /api/orders/live` — every open order with its lines.
///
/// A pure read of the projection: no decision, no write, and nothing that can fail. An order the
/// store has settled is gone from it, which is what keeps the answer the size of the store's live
/// trading rather than of its history. A line taken off before the kitchen saw it is left out too
/// (ADR-0263): it was never on the order for anyone, where a void stays listed as `VOIDED`.
pub(crate) async fn live_orders<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    respond(edge.live_orders())
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/orders/kitchen",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the kitchen board's tickets"))),
    responses(
        (status = 200, body = Vec<LiveOrderResponse>, description = "Every open order, and each paid order without a table that the kitchen \
                                      has not finished, fired on the current business day, in the shape `GET \
                                      /api/orders/live` answers with"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "kitchen",
))]
/// `GET /api/orders/kitchen` — what the kitchen still has to make, in the same shape.
///
/// A read, like the live one; it also ends the day for a paid order fired on an earlier business
/// day, which then leaves the board and has its notes forgotten.
pub(crate) async fn kitchen_orders<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    respond(edge.kitchen_orders())
}

/// The orders as the screens read them.
fn respond(orders: Vec<crate::app::LiveOrderView>) -> Response {
    let body: Vec<LiveOrderResponse> = orders
        .into_iter()
        .map(|order| LiveOrderResponse {
            order_id: order.order_id.to_string(),
            table_id: order.table_id.map(|id| id.to_string()),
            bill_id: order.bill_id.map(|id| id.to_string()),
            open_bill_ids: order
                .open_bill_ids
                .iter()
                .map(ToString::to_string)
                .collect(),
            sales_channel: order.sales_channel.map(WireEnum::as_wire),
            guest_count: order.guest_count,
            vendor_name: order.vendor_name.map(|name| name.as_str().to_owned()),
            told_ready: order.told_ready.then_some(true),
            lines: order
                .lines
                .into_iter()
                .map(|line| LiveLineResponse {
                    order_line_id: line.order_line_id.to_string(),
                    menu_item_id: line.menu_item_id.to_string(),
                    display_name: line.display_name.as_str().to_owned(),
                    quantity: line.quantity,
                    line_total: line.line_total,
                    state: line.state.as_wire().to_owned(),
                    bumped: line.bumped,
                    bumped_time: line.bumped_time,
                    fired_time: line.fired_time,
                    modifier_menu_item_ids: line
                        .modifier_menu_item_ids
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                    modifier_choices: line.modifier_choices,
                    seat: line.seat,
                    course_id: line.course_id.map(|id| id.to_string()),
                    station_id: line.station_id.map(|id| id.to_string()),
                    note_present: line.note_present,
                    note: line.note.map(|note| note.as_str().to_owned()),
                    component_shares: line
                        .component_shares
                        .iter()
                        .map(ComponentShareResponse::from_share)
                        .collect(),
                })
                .collect(),
        })
        .collect();
    (StatusCode::OK, Json(body)).into_response()
}
