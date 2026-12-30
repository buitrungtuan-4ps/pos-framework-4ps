// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The one error shape, and the two properties that keep it honest.
//!
//! Both are about *disagreement*, which is the failure mode an error path has that a success
//! path does not: a body that says one thing while the status line says another. A client reads
//! whichever it trusts, and is then acting on an error the server did not send.

use super::campaigns::{CampaignRequest, build_campaign};
use super::config_nodes::parse_known_tokens;
use super::inventory::{
    IngredientRequest, RecipeRequest, SupplierRequest, build_ingredient, build_recipe,
    build_supplier,
};
use super::{FieldRefusal, api_error, error_response};
use axum::http::StatusCode;
use axum::response::Response;
use pos_cloud_api::response::http_status;
use pos_cloud_reports::dashboard::rollup::WindowError;
use pos_cloud_reports::refusal::window_refusal;
use pos_ports::{PortError, PortName};
use pos_proto::enums::SalesChannel;
use pos_proto::error::ErrorBody;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::WireEnum as _;
use pos_proto::{CampaignId, IngredientId, MenuItemId, SupplierId};
use pos_proto::{ErrorResponse, ErrorStatus};

/// Every canonical status, `Unspecified` included — a server never emits it, but if one ever
/// leaked through `http_status` it must still produce a valid code rather than panic.
fn every_status() -> impl Iterator<Item = ErrorStatus> {
    ErrorStatus::ALL.iter().copied()
}

/// Reads a response's status line and its parsed body together, because the point of every test
/// here is that the two agree.
async fn read(response: Response) -> (StatusCode, ErrorBody) {
    let status = response.status();
    assert_eq!(
        response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("application/json"),
        "an error body is JSON, or a client parsing the envelope reads plain text instead"
    );
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("collect the error body");
    let parsed: ErrorResponse = serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        panic!(
            "the body is not the AIP-193 envelope ({error}): {}",
            String::from_utf8_lossy(&bytes)
        )
    });
    (status, parsed.error)
}

#[test]
fn every_status_maps_to_a_valid_code() {
    // `http_status` falls back to 500 on an unmappable code. This is the test that makes that
    // fallback dead rather than a silent reinterpretation of somebody's 4xx.
    for status in every_status() {
        let code = status.http_code();
        assert_eq!(
            StatusCode::from_u16(code)
                .ok()
                .map(|mapped| mapped.as_u16()),
            Some(code),
            "{status} maps to {code}, which is not a valid HTTP status code"
        );
        assert_eq!(http_status(status).as_u16(), code, "{status}");
    }
}

#[tokio::test]
async fn the_status_line_and_the_body_cannot_disagree() {
    for status in every_status() {
        let (line, body) = read(api_error(status, "a message")).await;
        assert_eq!(
            line.as_u16(),
            status.http_code(),
            "{status}: the status line"
        );
        assert_eq!(body.code, status.http_code(), "{status}: the body's code");
        assert_eq!(
            body.status.as_wire(),
            status.as_wire(),
            "{status}: the token"
        );
        assert_eq!(body.message, "a message", "{status}: the message");
        assert!(body.details.is_empty(), "{status}: no detail was asked for");
    }
}

#[tokio::test]
async fn a_port_error_answers_with_its_own_status_rather_than_five_hundred() {
    // The match this replaced sent NotFound, AlreadyExists, PermissionDenied and Unauthenticated
    // to 500 — telling a client the server had broken when the client's own request was at
    // fault, and inviting a retry that could never succeed. Only `ingest` reaches this today and
    // none of those four is reachable from it, so nothing was mis-answering; deriving the code
    // is what stops the *next* caller inheriting the trap. This test is that guarantee: it fails
    // if the match ever comes back.
    for status in every_status() {
        let error = PortError::new(PortName::EventStore, status, "the port refused");
        let (line, body) = read(error_response(&error)).await;
        assert_eq!(
            line.as_u16(),
            status.http_code(),
            "{status} answered {line}, not the code its own status implies"
        );
        assert_eq!(body.status.as_wire(), status.as_wire(), "{status}");
    }
}

#[tokio::test]
async fn an_unrecognised_token_names_the_field_and_lists_the_accepted_set() {
    // The old refusal was `"{token} is not a recognised value"` as plain text: it named neither
    // the field nor the set, which between them are the only two things a caller can act on.
    let refusal = parse_known_tokens::<SalesChannel>("enabled", &["NOT_A_CHANNEL".to_owned()])
        .expect_err("an unknown token is refused");
    let (line, body) = read(refusal).await;
    assert_eq!(line, StatusCode::BAD_REQUEST);
    assert_eq!(body.status.as_wire(), "INVALID_ARGUMENT");
    assert_eq!(
        body.details
            .iter()
            .map(|detail| (detail.field.as_str(), detail.reason.as_str()))
            .collect::<Vec<_>>(),
        vec![("enabled", "INVALID_ENUM_VALUE")],
        "the field the caller sent, not the token it sent in it"
    );
    assert!(
        body.message.contains("DINE_IN"),
        "the message lists the set: {}",
        body.message
    );
    assert!(
        !body.message.contains("UNSPECIFIED"),
        "and does not offer the token the parser refuses: {}",
        body.message
    );
}

#[tokio::test]
async fn a_window_refusal_names_the_bound_unless_neither_is_wrong_alone() {
    // The split is the point: `RollupWindow::new` checked both bounds in one loop and threw away
    // which had failed, one line before the caller needed it.
    for (error, expected) in [
        (WindowError::MalformedFrom, Some(("from", "INVALID_FORMAT"))),
        (WindowError::MalformedTo, Some(("to", "INVALID_FORMAT"))),
        (WindowError::LimitTooSmall, Some(("limit", "OUT_OF_RANGE"))),
        // The exception, and the one worth stating: `from` and `to` are each fine and only their
        // order is wrong, so naming either would send half of callers to the wrong input.
        (WindowError::Inverted, None),
    ] {
        let (line, body) = read(window_refusal(error)).await;
        assert_eq!(line, StatusCode::BAD_REQUEST, "{error:?}");
        assert_eq!(
            body.details
                .iter()
                .map(|detail| (detail.field.as_str(), detail.reason.as_str()))
                .collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>(),
            "{error:?}"
        );
    }
}

/// Every field a builder names is one its request struct actually deserialises, at the path a
/// caller would address it by.
///
/// The request goes through `serde_json` rather than being constructed, which is the whole
/// point: it pins the wire name, the struct and the refusal to each other. #150 found five
/// shipped `details` entries naming fields no request carried (`tax_rates` where the struct has
/// `rates`), and every one of them looked correct beside its neighbours — a console marking
/// `details.field` would have marked an input the caller never sent.
///
/// Nested values carry their **full path**, so `action.rate` rather than `rate`: the console
/// addresses the input the reader sees, instead of guessing which parent a leaf belongs to.
/// Reads a builder's refusal down to the `(field, reason)` pairs it carries.
async fn refusal_details(refusal: FieldRefusal) -> Vec<(String, String)> {
    let (line, body) = read(refusal.into_response()).await;
    assert_eq!(line, StatusCode::BAD_REQUEST);
    body.details
        .into_iter()
        .map(|detail| (detail.field, detail.reason))
        .collect()
}

/// Reads a JSON body into a request struct the way axum does.
///
/// From text rather than `from_value`, because `CurrencyCode` deserialises from a borrowed
/// string — going through the owned tree would fail on the very field this is here to exercise.
fn request<T: serde::de::DeserializeOwned>(body: &serde_json::Value) -> T {
    serde_json::from_str(&body.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

#[tokio::test]
async fn the_campaign_builder_names_a_field_its_own_request_carries() {
    let campaign_id = CampaignId::new(Ulid::from_u128(1));
    let base = serde_json::json!({
        "tenant_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        "name": "Happy hour",
        "kind": "bill_level",
        "priority": 1,
        "action": { "type": "percentage", "rate": { "numerator": 10, "denominator": 100 } },
    });
    let with = |patch: &serde_json::Value| -> CampaignRequest {
        let mut body = base.clone();
        for (key, value) in patch.as_object().unwrap_or_else(|| unreachable!()) {
            body[key] = value.clone();
        }
        request(&body)
    };

    // Each schedule bound is named separately. Before this both were checked by one `if` that
    // OR'd them and named neither, so a caller who sent both could not tell which was refused.
    let cases = [
        (serde_json::json!({ "name": "  " }), "name", "REQUIRED"),
        (
            serde_json::json!({
                "conditions": { "schedule": { "days": 127, "start_minute": 9999, "end_minute": 60 } },
            }),
            "conditions.schedule.start_minute",
            "OUT_OF_RANGE",
        ),
        (
            serde_json::json!({
                "conditions": { "schedule": { "days": 127, "start_minute": 60, "end_minute": 9999 } },
            }),
            "conditions.schedule.end_minute",
            "OUT_OF_RANGE",
        ),
        (
            serde_json::json!({ "conditions": { "channels": ["NOT_A_CHANNEL"] } }),
            "conditions.channels",
            "INVALID_ENUM_VALUE",
        ),
        (
            serde_json::json!({
                "action": { "type": "percentage", "rate": { "numerator": -1, "denominator": 100 } },
            }),
            "action.rate",
            "OUT_OF_RANGE",
        ),
        (
            serde_json::json!({
                "action": {
                    "type": "amount_off",
                    "amount": { "currency_code": "VND", "amount_minor": -1 },
                },
            }),
            "action.amount",
            "OUT_OF_RANGE",
        ),
    ];
    for (patch, field, reason) in cases {
        let refusal = build_campaign(&with(&patch), campaign_id)
            .err()
            .unwrap_or_else(|| panic!("{field} must be refused"));
        assert_eq!(
            refusal_details(refusal).await,
            vec![(field.to_owned(), reason.to_owned())],
            "{field}"
        );
    }
}

/// The inventory builders, same property. See
/// [`the_campaign_builder_names_a_field_its_own_request_carries`] for why it is worth pinning.
#[tokio::test]
async fn the_inventory_builders_name_a_field_their_own_requests_carry() {
    for (body, field, reason) in [
        (
            serde_json::json!({
                "tenant_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                "name": " ",
                "unit": "UNIT_OF_MEASURE_GRAM",
            }),
            "name",
            "REQUIRED",
        ),
        (
            serde_json::json!({
                "tenant_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                "name": "Flour",
                "unit": "NOT_A_UNIT",
            }),
            "unit",
            "INVALID_ENUM_VALUE",
        ),
    ] {
        let ingredient: IngredientRequest = request(&body);
        let refusal = build_ingredient(&ingredient, IngredientId::new(Ulid::from_u128(1)))
            .err()
            .unwrap_or_else(|| panic!("{field} must be refused"));
        assert_eq!(
            refusal_details(refusal).await,
            vec![(field.to_owned(), reason.to_owned())],
            "{field}"
        );
    }

    for (body, field) in [
        (
            serde_json::json!({
                "tenant_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                "auto_86_threshold": -1,
            }),
            "auto_86_threshold",
        ),
        (
            serde_json::json!({
                "tenant_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                "lines": [{
                    "ingredient": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                    "per_unit": { "milli": 0 },
                }],
            }),
            "lines",
        ),
    ] {
        let recipe: RecipeRequest = request(&body);
        let refusal = build_recipe(&recipe, MenuItemId::new(Ulid::from_u128(1)))
            .err()
            .unwrap_or_else(|| panic!("{field} must be refused"));
        assert_eq!(
            refusal_details(refusal).await,
            vec![(field.to_owned(), "OUT_OF_RANGE".to_owned())],
            "{field}"
        );
    }

    let supplier: SupplierRequest = request(&serde_json::json!({
        "tenant_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
        "name": "\t",
    }));
    let refusal = build_supplier(&supplier, SupplierId::new(Ulid::from_u128(1)))
        .err()
        .unwrap_or_else(|| unreachable!("a blank supplier name is refused"));
    assert_eq!(
        refusal_details(refusal).await,
        vec![("name".to_owned(), "REQUIRED".to_owned())]
    );
}
