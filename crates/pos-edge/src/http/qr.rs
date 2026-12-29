// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The staff-confirmation queue: list the guest orders waiting, then confirm or refuse one
//! ([ADR-0116](../../../../docs/adr/0116-the-qr-hold-is-derived-and-it-gates-firing.md)).
//!
//! ADR-0012 and [ADR-0057](../../../../docs/adr/0057-qr-ordering.md) made staff confirmation the
//! protection on a printed QR code — *"what stops a passer-by ordering forty pizzas to a table they
//! are not sitting at"*. Until these routes existed there was nothing for a member of staff to press:
//! the hold was reported to the cloud and written to the idempotency ledger, and no code read it
//! back. These three routes are the missing half, and `POST /api/lines/{id}/fire` is where the hold
//! is now enforced.
//!
//! A rejection cites a reason from the managed list
//! ([ADR-0115](../../../../docs/adr/0115-reason-codes-are-a-managed-list.md)), validated for
//! `REASON_ACTION_REJECT_ORDER` before the event is written. `GET /api/orders/awaiting-confirmation`
//! carries the reasons the picker may offer, in the store's display language, so the till needs no
//! second read and no hardcoded list.

use std::sync::Arc;

use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Response};
use axum::{Json, http::StatusCode};
use serde::{Deserialize, Serialize};

use pos_core::decision::Actor;
use pos_ports::subject_store::SubjectStore;

use crate::delivery_answers::DeliveryAnswers;
use pos_edge_app::store::EdgeStore;
use pos_proto::ids::{OrderId, ReasonCodeId};
use pos_proto::menu::ModifierChoice;
use pos_proto::money::Money;
use pos_proto::quantity::Quantity;
use pos_proto::reason_codes::ReasonAction;

use crate::app::Edge;
use crate::http::{bad_request, error_response, parse_ulid};

/// One line of a waiting order, so staff can see what the guest asked for before agreeing to it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct WaitingLineResponse {
    display_name: String,
    quantity: Quantity,
    line_total: Money,
    /// The options chosen, as ids, as a live order's line carries them. Omitted when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modifier_menu_item_ids: Vec<String>,
    /// The options as a tree (ADR-0291). Omitted when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modifier_choices: Vec<ModifierChoice>,
    /// Whether the guest wrote a note for the line. `true` with no `note` is a note the edge lost to a
    /// restart, which a screen must say rather than hide (ADR-0157).
    note_present: bool,
    /// The guest's note while the edge holds it. Omitted when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    note: Option<String>,
}

/// One reason the till may offer for a refusal — id to send back, name to show.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct RejectReasonResponse {
    reason_code_id: String,
    code: String,
    display_name: String,
}

/// One guest order waiting for a member of staff.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct WaitingOrderResponse {
    order_id: String,
    /// The table the guest scanned, for a QR order; empty for a delivery order, which sits at no
    /// table (ADR-0215 decision 5).
    table_id: String,
    /// What the delivery vendor an order came through is called, where it came through one: the
    /// heading a member of staff sees in place of a table.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    vendor_name: Option<String>,
    items: Vec<WaitingLineResponse>,
    total: Money,
    /// Whether confirming also sends the order to the kitchen, under the store's or the vendor's
    /// `KITCHEN_RELEASE_CONFIRM_FIRES`
    /// ([ADR-0247](../../../../docs/adr/0247-a-guest-or-vendor-order-reaches-the-kitchen-as-the-store-chooses.md)),
    /// so the till names its button by what it does.
    confirm_fires: bool,
    /// Whether the app's quoted price differed from the store's menu past the vendor's tolerance
    /// ([ADR-0248](../../../../docs/adr/0248-a-delivery-order-is-priced-paid-and-reconciled-as-the-app-sold-it.md)
    /// decision 1), so staff check the order before accepting it. Left off while false.
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    price_differs: bool,
}

/// The queue, plus the reasons a refusal may cite.
///
/// One response rather than two reads: the picker is only ever opened from this screen, and a
/// till that had to fetch the reasons separately could show a refusal dialog with nothing in it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
struct WaitingResponse {
    orders: Vec<WaitingOrderResponse>,
    reject_reasons: Vec<RejectReasonResponse>,
}

/// The reason a refusal cites.
#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct RejectRequest {
    reason_code_id: ReasonCodeId,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/orders/awaiting-confirmation",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("guest orders waiting for staff, which every till on the floor shows"))),
    responses(
        (status = 200, body = WaitingResponse, description = "The guest orders waiting for staff, each with its table, its lines with their \
                                      options and notes, and its \
                                      total, and `reject_reasons`: the reasons a refusal may cite, in the \
                                      store's display language"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "orders",
))]
/// `GET /api/orders/awaiting-confirmation` — the guest orders waiting, and the refusal reasons.
pub(crate) async fn awaiting_confirmation<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let session = edge.session();
    let language = session.display_language.clone().unwrap_or_default();
    let orders = edge
        .orders_awaiting_staff_confirmation()
        .into_iter()
        .map(|order_id| {
            let (lines, table_id) = edge.waiting_order_view(order_id);
            // What the bill will charge, tax and fees included, as the vendor is answered (ADR-0248
            // decision 4); the lines' sum only if the order cannot be totalled.
            let total = edge.order_totals(order_id).map_or_else(
                |_| {
                    lines
                        .iter()
                        .try_fold(Money::zero(session.currency), |sum, line| {
                            sum.checked_add(line.line_total)
                        })
                        .unwrap_or_else(|_| Money::zero(session.currency))
                },
                |totals| totals.total_due,
            );
            WaitingOrderResponse {
                order_id: order_id.to_string(),
                table_id: table_id.map(|id| id.to_string()).unwrap_or_default(),
                vendor_name: edge
                    .order_vendor(order_id)
                    .map(|vendor| vendor.display_name.as_str().to_owned()),
                items: lines
                    .into_iter()
                    .map(|line| WaitingLineResponse {
                        display_name: line.display_name,
                        quantity: line.quantity,
                        line_total: line.line_total,
                        modifier_menu_item_ids: line
                            .modifier_menu_item_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect(),
                        modifier_choices: line.modifier_choices,
                        note_present: line.note_present,
                        note: line.note.map(|note| note.as_str().to_owned()),
                    })
                    .collect(),
                total,
                confirm_fires: edge.confirm_fires(order_id),
                price_differs: edge.order_price_differs(order_id),
            }
        })
        .collect();

    let reject_reasons = session
        .reason_codes
        .for_action(ReasonAction::RejectOrder)
        .map(|code| RejectReasonResponse {
            reason_code_id: code.id.to_string(),
            code: code.code.as_str().to_owned(),
            display_name: code.localized_name(&language).as_str().to_owned(),
        })
        .collect();

    Json(WaitingResponse {
        orders,
        reject_reasons,
    })
    .into_response()
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/confirm",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.order.confirm_qr"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
    ),
    responses(
        (status = 204, description = "Confirmed: the guest's order may now be fired, or, under \
                                      `KITCHEN_RELEASE_CONFIRM_FIRES`, has been fired with its tickets printed"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/orders/{id}/confirm` — release a guest's order to the kitchen. A delivery order's
/// slip prints once it is confirmed (ADR-0215 decision 3); the answer does not wait on the paper.
pub(crate) async fn confirm_order<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    printers: Option<Extension<Arc<crate::printing::Printers>>>,
    answers: Option<Extension<DeliveryAnswers>>,
    Path(id): Path<String>,
) -> Response
where
    S: EdgeStore + SubjectStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    match edge.confirm_inbound_order(actor, order_id).await {
        Ok(fired) => {
            // A ticket per line the confirmation sent (ADR-0247), after the commit as for any send.
            let _tickets = super::lines::fired_with_tickets(
                printers.as_ref().map(|Extension(printers)| printers),
                &edge,
                Some(actor.device_id),
                fired,
            )
            .await;
            crate::delivery_slips::confirmed(
                printers
                    .as_ref()
                    .map(|Extension(printers)| printers.as_ref()),
                answers.as_ref().map(|Extension(answers)| answers),
                &edge,
                order_id,
            )
            .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => error_response(&error),
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/reject",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.order.confirm_qr"))),
    params(
        ("id" = String, Path, description = "The order's id, a ULID"),
    ),
    request_body(
        content = RejectRequest, description = "`reason_code_id`, a reason the managed list offers for refusing an order",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Refused, with the reason recorded, and the order closed"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/orders/{id}/reject` — refuse a guest's order, with a reason, and close it. A delivery
/// order is rejected with its vendor, citing the reason (ADR-0215 decision 4).
pub(crate) async fn reject_order<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    answers: Option<Extension<DeliveryAnswers>>,
    Path(id): Path<String>,
    Json(request): Json<RejectRequest>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    // Read before the refusal closes the order, which forgets its vendor.
    let vendor = edge.order_vendor(order_id);
    match edge
        .reject_inbound_order(actor, order_id, request.reason_code_id)
        .await
    {
        Ok(()) => {
            crate::delivery_slips::refused(
                answers.as_ref().map(|Extension(answers)| answers),
                vendor.as_ref(),
                order_id,
                request.reason_code_id,
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => error_response(&error),
    }
}
