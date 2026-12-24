// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET` and `POST /api/orders/{id}/recipient`: a delivery order's recipient, typed at the till
//! ([ADR-0265](../../../../docs/adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md)).
//!
//! The name, phone and address stay in the edge's subject store under the order's id. They are
//! never in an event, a log, a ticket or the cloud, and the store's sweep masks them when the
//! store's days run out. Off unless the store turns `counter.delivery_recipient` on.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use pos_core::decision::Actor;
use pos_ports::event_store::EventStore;
use pos_ports::subject_store::SubjectStore;
use pos_proto::ids::OrderId;

use crate::app::Recipient;
use crate::http::counter::CounterDeps;
use crate::http::{bad_request, error_response, parse_ulid};
use crate::queue::QueueNumberAuthority;

/// A delivery order's recipient as the till sends and reads it: each part optional.
///
/// `Debug` is not derived, so a request cannot reach a log through a formatted value.
#[derive(Default, Deserialize, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(super) struct RecipientBody {
    /// Up to 120 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    name: Option<String>,
    /// Up to 32 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    phone: Option<String>,
    /// Up to 500 characters, on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    address: Option<String>,
}

impl From<Recipient> for RecipientBody {
    fn from(recipient: Recipient) -> Self {
        Self {
            name: recipient.name,
            phone: recipient.phone,
            address: recipient.address,
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/orders/{id}/recipient",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("a delivery order's recipient, masked by its own rule (ADR-0215)"))),
    params(
        ("id" = String, Path, description = "The delivery order's id, a ULID"),
    ),
    responses(
        (status = 200, body = RecipientBody, description = "The recipient kept for the order: any of `name`, `phone` and \
                                      `address`. Empty where none is kept, where it was masked, or where the store \
                                      keeps no recipients. Each read is audited by order and person, never by value"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
        (status = 409, description = "Refused: the person lacks `sales.line.add`"),
        (status = 503, description = "The store is unavailable"),
    ),
    tag = "orders",
))]
/// `GET /api/orders/{id}/recipient` — the recipient kept for a delivery order (ADR-0265).
pub(super) async fn read_recipient<S, Q>(
    State(deps): State<Arc<CounterDeps<S, Q>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
    Q: QueueNumberAuthority + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    match deps.edge.recipient(actor, order_id).await {
        Ok(recipient) => Json(RecipientBody::from(recipient)).into_response(),
        Err(error) => error_response(&error),
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/orders/{id}/recipient",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.line.add"))),
    params(
        ("id" = String, Path, description = "The delivery order's id, a ULID"),
    ),
    request_body(
        content = RecipientBody, description = "Any of `name` (120 characters), `phone` (32) and `address` (500), with \
                       no control character; a part empty or absent is not kept, and all three empty clear the \
                       recipient. Kept on the store only, never in an event, a log or the cloud",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Written, or cleared"),
        (status = 400, description = "The id is not a ULID, or a part is too long or has a control character"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, the store keeps no recipients \
                                      (`RECIPIENT_OFF`), or the order is no open delivery order (`UNKNOWN_ORDER`)"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "orders",
))]
/// `POST /api/orders/{id}/recipient` — write or clear a delivery order's recipient, where the store
/// keeps them (ADR-0265).
pub(super) async fn write_recipient<S, Q>(
    State(deps): State<Arc<CounterDeps<S, Q>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
    Json(request): Json<RecipientBody>,
) -> Response
where
    S: EventStore + SubjectStore + Send + Sync + 'static,
    Q: QueueNumberAuthority + 'static,
{
    let Some(order_id) = parse_ulid(&id).map(OrderId::new) else {
        return bad_request("an order id is a ULID");
    };
    let recipient = match Recipient::parse(
        request.name.as_deref(),
        request.phone.as_deref(),
        request.address.as_deref(),
    ) {
        Ok(recipient) => recipient,
        Err(refused) => return bad_request(refused),
    };
    match deps.edge.set_recipient(actor, order_id, recipient).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error),
    }
}
