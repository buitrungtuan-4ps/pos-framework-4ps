// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Taking the store's current tax rates on an unpaid bill
//! ([ADR-0355](../../../../docs/adr/0355-a-bill-keeps-the-terms-it-opened-with.md) decision 6).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Response};
use pos_core::decision::Actor;
use pos_edge_app::store::EdgeStore;
use pos_proto::ids::BillId;

use super::check::CheckResponse;
use super::{bad_request, error_response, parse_ulid};
use crate::app::Edge;

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/bills/{id}/retax",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("billing.bill.open"))),
    params(("id" = String, Path, description = "The bill's id, a ULID")),
    responses(
        (status = 200, body = CheckResponse, description = "What the bill now owes, in the shape `GET /api/orders/{id}/check` \
                                      answers with. A bill whose rates stand is answered as it is"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement"),
        (status = 409, description = "Refused: the bill is not open, a card is being asked for it, or the \
                                      person lacks the permission. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "bills",
))]
/// `POST /api/bills/{id}/retax` — compute an unpaid bill under the store's current tax rates, what a
/// payment refused with `BILL_RATES_CHANGED` asks for.
pub(crate) async fn retax_bill<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let Some(bill_id) = parse_ulid(&id).map(BillId::new) else {
        return bad_request("a bill id is a ULID");
    };
    match edge.retax_bill(actor, bill_id).await {
        Ok(totals) => Json(CheckResponse::of(&totals, &edge.session())).into_response(),
        Err(error) => error_response(&error),
    }
}
