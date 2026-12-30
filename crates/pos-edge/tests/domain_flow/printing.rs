// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Test pages, pre-bills, copies and which printer takes them.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::printing::Printers;
use pos_proto::devices::PublishedDevices;
use pos_proto::ids::{DeviceId, TableId};
use pos_proto::ulid::Ulid;
use serde_json::json;

use super::{
    Recorder, Recorders, a_line_body, app, app_with, app_with_permissions, counter_printer, send,
    send_for_reason, vnd,
};

#[tokio::test]
async fn a_manager_prints_a_test_page_on_a_published_printer() {
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let (app, token) = app_with_permissions(
        Some((printers, PublishedDevices::new(vec![counter_printer()]))),
        PermissionSet::default().with(Permission::ManageDevices),
    )
    .await;

    let (status, listed) = send(app.clone(), &token, "GET", "/api/printers", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed[0]["name"], "Counter");
    let printer = listed[0]["device_id"].as_str().expect("an id").to_owned();

    let (status, outcome) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/printers/{printer}/test"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome["print"], "PRINTED");
    assert!(
        !recorder.written.lock().expect("recorder").is_empty(),
        "bytes reached the printer's transport"
    );

    // A printer this store never published is not guessed at.
    let unknown = DeviceId::new(Ulid::from_u128(0x9999));
    let (_, missing) = send(
        app,
        &token,
        "POST",
        &format!("/api/printers/{unknown}/test"),
        None,
    )
    .await;
    assert_eq!(missing["print"], "NO_PRINTER");
}

#[tokio::test]
async fn a_test_page_needs_a_manager() {
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let (app, token) = app_with(Some((
        printers,
        PublishedDevices::new(vec![counter_printer()]),
    )))
    .await;
    let printer = counter_printer().device_id;
    let (status, reason) = send_for_reason(
        app,
        &token,
        "POST",
        &format!("/api/printers/{printer}/test"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(reason.as_deref(), Some("PERMISSION_DENIED"));
    assert!(
        recorder.written.lock().expect("recorder").is_empty(),
        "no paper for a refusal"
    );
}

/// A table asks to see its bill before paying: the pre-bill reaches the receipt printer, says it is
/// not a receipt, and takes no receipt number — the settle that follows is still receipt one.
#[tokio::test]
async fn a_table_prints_its_pre_bill_and_the_receipt_number_is_untouched() {
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let (app, token) = app_with(Some((
        printers,
        PublishedDevices::new(vec![counter_printer()]),
    )))
    .await;
    let table = TableId::new(Ulid::from_u128(703));
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    let (_, bill) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();

    let (status, printed) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/check/print"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(printed["prints"], json!(["PRINTED"]));
    {
        let written = recorder.written.lock().expect("the recorder");
        assert_eq!(written.len(), 1, "one pre-bill");
        let bytes = written.first().expect("the pre-bill");
        let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
        assert!(contains(b"PRE-BILL"), "it says what it is");
        assert!(contains(b"Not a receipt"), "and what it is not");
        assert!(!contains(b"#1"), "it carries no receipt number");
    }

    // Asking again prints again: a guest who lost the first copy gets a second.
    let (_, again) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/bills/{bill_id}/check/print"),
        None,
    )
    .await;
    assert_eq!(again["prints"], json!(["PRINTED"]));
    assert_eq!(recorder.written.lock().expect("the recorder").len(), 2);

    let (_, settled) = send(
        app,
        &token,
        "POST",
        &format!("/api/bills/{bill_id}/settle"),
        Some(json!({
            "payments": [{
                "method": "PAYMENT_METHOD_CASH",
                "tendered": vnd(165_000),
                "applied_to_bill": vnd(165_000),
            }],
        })),
    )
    .await;
    assert_eq!(settled["receipt_number"], 1, "a pre-bill used no number");
}

/// A table with nothing on it has nothing to print, and a till is told so rather than being handed
/// an empty success it would read as paper on the way.
#[tokio::test]
async fn a_pre_bill_for_a_free_table_is_nothing_to_print() {
    let (app, token) = app().await;
    let table = TableId::new(Ulid::from_u128(704));
    let (status, reason) = send_for_reason(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/check/print"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reason.as_deref(), Some("NOTHING_TO_PRINT"));

    // Seated with a line and no dispatcher: the pre-bill is honest about the missing printer.
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    let (status, printed) = send(
        app,
        &token,
        "POST",
        &format!("/api/tables/{table}/check/print"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(printed["prints"], json!(["NO_PRINTER"]));
}

/// A store the cloud has published no connection to lists none, which the Devices screen reads as
/// "every family on its offline path" rather than an error.
#[tokio::test]
async fn a_store_with_no_published_connection_lists_none() {
    let (app, token) = app().await;
    let (status, listed) = send(app, &token, "GET", "/api/integrations", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed, json!([]));
}
