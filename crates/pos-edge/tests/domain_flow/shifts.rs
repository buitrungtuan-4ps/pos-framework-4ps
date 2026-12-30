// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cash shift over HTTP: opening, the count, the close and its report.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_core::permission::PermissionSet;
use pos_edge::printing::Printers;
use pos_proto::Open;
use pos_proto::devices::PublishedDevices;
use pos_proto::ids::TableId;
use pos_proto::shift::{NoShiftSelling, PublishedShift};
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{
    Recorder, Recorders, app, app_with, app_with_shift, counter_printer, send, send_for_reason, vnd,
};

#[tokio::test]
async fn a_shift_opens_counts_blind_and_closes_over_http() {
    let (app, token) = app().await;

    // Open with a 500k float.
    let (status, opened) = send(
        app.clone(),
        &token,
        "POST",
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(opened["state"], "SHIFT_STATE_OPEN");
    let shift_id = opened["shift_id"].as_str().expect("a shift id").to_owned();

    // Count: blind, so the response reveals no expectation and no variance.
    let (status, counted) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/count"),
        Some(json!({ "counted_minor": 500_000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(counted["state"], "SHIFT_STATE_COUNTED");
    assert!(
        counted.get("expected_amount").is_none(),
        "the count is blind"
    );
    assert!(counted.get("variance").is_none(), "the count is blind");

    // Close: now the expected amount and the (zero) variance are revealed.
    let (status, closed) = send(
        app,
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/close"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(closed["state"], "SHIFT_STATE_CLOSED");
    assert_eq!(closed["expected_amount"], json!(vnd(500_000)));
    assert_eq!(closed["variance"], json!(vnd(0)));
    assert_eq!(closed["print_shift_report"], true);
}

/// A store that turns the blind close off (ADR-0160 decision 2) is told what the drawer should
/// hold on every answer before the close, so the count can be made against it. The variance is still
/// the close's alone.
#[tokio::test]
async fn a_store_whose_count_is_not_blind_sees_the_expectation_before_the_close() {
    let open_count = PublishedShift {
        blind_close: Some(false),
        ..PublishedShift::default()
    };
    let (app, token) = app_with_shift(None, PermissionSet::default(), open_count).await;

    let (status, opened) = send(
        app.clone(),
        &token,
        "POST",
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(opened["expected_amount"], json!(vnd(500_000)));
    let shift_id = opened["shift_id"].as_str().expect("a shift id").to_owned();

    // A reason the store lists for a paid out: the framework's default list has "Making change".
    let (_, listed) = send(app.clone(), &token, "GET", "/api/reason-codes", None).await;
    let reason = listed["reasons"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|reason| {
            reason["applies_to"]
                .as_array()
                .is_some_and(|acts| acts.iter().any(|act| act == "REASON_ACTION_CASH_PAID_OUT"))
        })
        .expect("a reason for a paid out")["reason_code_id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let (status, paid_out) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/paid-out"),
        Some(json!({ "amount_minor": 20_000, "reason_code_id": reason })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paid_out}");
    assert_eq!(
        paid_out["expected_amount"],
        json!(vnd(480_000)),
        "a movement moves what is shown"
    );

    let (_, current) = send(app.clone(), &token, "GET", "/api/shifts/current", None).await;
    assert_eq!(current["expected_amount"], json!(vnd(480_000)));
    assert!(current.get("variance").is_none(), "{current}");

    let (status, counted) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/count"),
        Some(json!({ "counted_minor": 470_000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(counted["expected_amount"], json!(vnd(480_000)));
    assert!(
        counted.get("variance").is_none(),
        "the variance is the close's alone"
    );

    let (status, closed) = send(
        app,
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/close"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(closed["expected_amount"], json!(vnd(480_000)));
    assert_eq!(closed["variance"], json!(vnd(-10_000)));
}

#[tokio::test]
async fn the_open_shift_is_readable_by_a_device_that_reloads() {
    let (app, token) = app().await;

    // Nothing open is the ordinary morning state, and it is an answer, not an error.
    let (status, none) = send(app.clone(), &token, "GET", "/api/shifts/current", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(none, Value::Null);

    let (_, opened) = send(
        app.clone(),
        &token,
        "POST",
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    let shift_id = opened["shift_id"].as_str().expect("a shift id").to_owned();

    // A reload reads the shift another request opened: same id, same state, and blind.
    let (status, current) = send(app.clone(), &token, "GET", "/api/shifts/current", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(current["shift_id"], shift_id.as_str());
    assert_eq!(current["state"], "SHIFT_STATE_OPEN");
    assert!(
        current.get("expected_amount").is_none(),
        "the read is blind"
    );

    let (_, _) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/count"),
        Some(json!({ "counted_minor": 480_000 })),
    )
    .await;
    let (_, current) = send(app.clone(), &token, "GET", "/api/shifts/current", None).await;
    assert_eq!(current["state"], "SHIFT_STATE_COUNTED");
    assert_eq!(current["counted_amount"], json!(vnd(480_000)));
    assert!(
        current.get("expected_amount").is_none() && current.get("variance").is_none(),
        "a counted shift is still blind until it closes"
    );

    let (_, _) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/close"),
        None,
    )
    .await;
    let (_, after) = send(app, &token, "GET", "/api/shifts/current", None).await;
    assert_eq!(after, Value::Null, "a closed shift is not the current one");
}

#[tokio::test]
async fn a_store_that_refuses_selling_without_a_shift_says_so_until_one_opens() {
    let refusing = PublishedShift {
        no_shift_selling: Open::from_known(NoShiftSelling::Refuse),
        ..PublishedShift::default()
    };
    let (app, token) = app_with_shift(None, PermissionSet::default(), refusing).await;
    let seat = format!("/api/tables/{}/seat", TableId::new(Ulid::from_u128(780)));

    let (status, reason) = send_for_reason(app.clone(), &token, "POST", &seat, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reason.as_deref(), Some("OPEN_SHIFT_REQUIRED"));
    let counter = Some(json!({}));
    let (status, reason) =
        send_for_reason(app.clone(), &token, "POST", "/api/orders", counter).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reason.as_deref(), Some("OPEN_SHIFT_REQUIRED"));

    let open = Some(json!({ "opening_float": vnd(500_000) }));
    let (status, _) = send(app.clone(), &token, "POST", "/api/shifts", open).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(app, &token, "POST", &seat, None).await;
    assert_eq!(status, StatusCode::OK, "a table seats once a shift is open");
}

/// Closing a shift puts its report on the receipt printer, and says so in the close response.
#[tokio::test]
async fn closing_a_shift_prints_its_report() {
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let (app, token) = app_with(Some((
        printers,
        PublishedDevices::new(vec![counter_printer()]),
    )))
    .await;
    let (_, opened) = send(
        app.clone(),
        &token,
        "POST",
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    let shift_id = opened["shift_id"].as_str().expect("a shift id").to_owned();
    assert!(
        opened.get("shift_report_print").is_none(),
        "only a close prints"
    );
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/count"),
        Some(json!({ "counted_minor": 480_000 })),
    )
    .await;

    let (status, closed) = send(
        app,
        &token,
        "POST",
        &format!("/api/shifts/{shift_id}/close"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(closed["shift_report_print"], "PRINTED");
    let written = recorder.written.lock().expect("the recorder");
    assert_eq!(written.len(), 1, "one close, one report");
    let bytes = written.first().expect("the report");
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
    assert!(contains(b"SHIFT REPORT"));
    assert!(contains(b"Short"), "20k under the float reads as short");
}
