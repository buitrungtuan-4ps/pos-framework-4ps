// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Fees, payments and the drawer when a bill is settled.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::printing::Printers;
use pos_proto::Open;
use pos_proto::devices::{DeviceConnection, DeviceKind, PublishedDevice, PublishedDevices};
use pos_proto::fees::PublishedFees;
use pos_proto::ids::{DeviceId, TableId};
use pos_proto::shift::PublishedShift;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use serde_json::json;

use super::{
    Recorder, Recorders, STAFF_CODE, STAFF_PIN, a_line_body, app, app_with, app_with_config,
    counter_printer, send, send_for_reason, settle_a_table_with, vnd,
};

/// The check reads name each fee a bill charges (ADR-0159 decision 4): before the bill opens, as the
/// rules in force would charge it, and once it is open, as the bill froze them. The settle takes the
/// figure the check quoted.
#[tokio::test]
async fn a_check_shows_each_fee_and_the_settle_takes_its_total() {
    let service: PublishedFees = serde_json::from_str(
        &json!({ "fees": [{
            "fee_id": "01JQ0000000000000000000003",
            "code": "SERVICE",
            "display_name": "Service charge",
            "kind": "FEE_KIND_PERCENT",
            "rate": { "numerator": 5, "denominator": 100 },
        }] })
        .to_string(),
    )
    .expect("a fees node");
    let (app, token) = app_with_config(
        None,
        PermissionSet::default(),
        PublishedShift::default(),
        service,
    )
    .await;
    let table = TableId::new(Ulid::from_u128(701));
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    let (status, _) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 5% of 150,000, and the 10% tax on 157,500, of which 750 is the fee's. A rule that says
    // nothing about waiving is not waivable (ADR-0159 decision 5).
    let fee_line = json!([{
        "fee_id": "01JQ0000000000000000000003",
        "code": "SERVICE",
        "display_name": "Service charge",
        "amount": vnd(7_500),
        "tax": vnd(750),
        "waivable": false,
    }]);
    let (status, check) = send(
        app.clone(),
        &token,
        "GET",
        &format!("/api/tables/{table}/check"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(check["fee_lines"], fee_line, "{check}");
    assert_eq!(check["total_due"], json!(vnd(173_250)));

    let (_, bill) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();
    for uri in [
        format!("/api/bills/{bill_id}/check"),
        format!("/api/tables/{table}/check"),
    ] {
        let (status, check) = send(app.clone(), &token, "GET", &uri, None).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(check["fee_lines"], fee_line, "{uri}: {check}");
        assert_eq!(check["total_due"], json!(vnd(173_250)), "{uri}");
    }

    let (status, settled) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/bills/{bill_id}/settle"),
        Some(json!({
            "payments": [{
                "method": "PAYMENT_METHOD_CASH",
                "tendered": vnd(173_250),
                "applied_to_bill": vnd(173_250),
            }],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{settled}");
    assert_eq!(settled["state"], "BILL_STATE_SETTLED");
}

#[tokio::test]
async fn settling_a_bill_puts_the_receipt_on_the_stores_published_printer() {
    // The whole point of C2: `print_receipt` has been true on every settle since P5 and nothing ever
    // constructed a job. This drives the shipped route and asserts paper (ADR-0100).
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let counter_printer = PublishedDevice {
        device_id: DeviceId::new(Ulid::from_u128(0x9100)),
        kind: DeviceKind::Printer.into(),
        connection: DeviceConnection::Network.into(),
        address: "192.0.2.10:9100".to_owned(),
        name: DisplayName::new("Counter"),
        // No station: this is the receipt printer.
        station_id: None,
        // No agent: the edge opens the address itself, which is what this test drives.
        agent_device_id: None,
        drawer_attached: false,
        paper_width: Open::default(),
        cuts_paper: None,
        receipt_printer_id: None,
        receipt_language: Open::default(),
        receipt_second_language: Open::default(),
        opening_float_minor: None,
        device_class: Open::default(),
    };
    let (app, token) = app_with(Some((
        printers,
        PublishedDevices::new(vec![counter_printer]),
    )))
    .await;

    let table = TableId::new(Ulid::from_u128(702));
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

    let (status, settled) = send(
        app.clone(),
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

    assert_eq!(status, StatusCode::OK);
    assert_eq!(settled["receipt_print"], "PRINTED");
    let written = recorder.written.lock().expect("the recorder");
    assert_eq!(written.len(), 1, "one settle, one receipt");
    let bytes = written.first().expect("the receipt");
    assert!(
        bytes.windows(2).any(|window| window == b"#1"),
        "the gapless receipt number is on the paper"
    );
}

#[tokio::test]
async fn a_cash_settle_opens_the_marked_drawer_and_a_card_settle_does_not() {
    // ADR-0165 decision 4, over the shipped route: the drawer opens for cash, and only for cash, and
    // it opens before the receipt prints, because the cashier needs the change first.
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let with_drawer = PublishedDevice {
        connection: DeviceConnection::Usb.into(),
        address: "/dev/usb/lp0".to_owned(),
        drawer_attached: true,
        ..counter_printer()
    };
    let (app, token) = app_with(Some((printers, PublishedDevices::new(vec![with_drawer])))).await;

    let cash = settle_a_table_with(
        &app,
        &token,
        TableId::new(Ulid::from_u128(705)),
        "PAYMENT_METHOD_CASH",
    )
    .await;
    assert_eq!(cash["drawer_open"], "OPENED");
    assert_eq!(cash["receipt_print"], "PRINTED");
    {
        let written = recorder.written.lock().expect("the recorder");
        assert_eq!(written.len(), 2, "a kick and a receipt");
        assert_eq!(
            written.first(),
            Some(&printer_escpos::escpos::DRAWER_KICK.to_vec()),
            "the drawer opens before the receipt prints"
        );
    }

    let card = settle_a_table_with(
        &app,
        &token,
        TableId::new(Ulid::from_u128(706)),
        "PAYMENT_METHOD_CARD",
    )
    .await;
    assert!(
        card.get("drawer_open").is_none(),
        "a card payment asks nothing of the drawer: {card}"
    );
    assert_eq!(card["receipt_print"], "PRINTED");
    assert_eq!(
        recorder.written.lock().expect("the recorder").len(),
        3,
        "the card settle printed its receipt and kicked nothing"
    );
}

#[tokio::test]
async fn cash_paid_out_over_http_opens_the_drawer_and_the_shift_keeps_it() {
    // ADR-0165 decisions 1 and 4 over the shipped routes: a paid out is recorded against the shift,
    // the drawer opens for the cash to come out, and a reload still shows it.
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))));
    let with_drawer = PublishedDevice {
        connection: DeviceConnection::Usb.into(),
        address: "/dev/usb/lp0".to_owned(),
        drawer_attached: true,
        ..counter_printer()
    };
    let (app, token) = app_with(Some((printers, PublishedDevices::new(vec![with_drawer])))).await;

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

    let (status, shift) = send(
        app.clone(),
        &token,
        "POST",
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shift}");
    let shift_id = shift["shift_id"].as_str().expect("a shift id").to_owned();
    let paid_out = format!("/api/shifts/{shift_id}/paid-out");

    let (status, zero) = send(
        app.clone(),
        &token,
        "POST",
        &paid_out,
        Some(json!({ "amount_minor": 0, "reason_code_id": reason })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "nothing is paid out: {zero}"
    );

    let (status, paid) = send(
        app.clone(),
        &token,
        "POST",
        &paid_out,
        Some(json!({ "amount_minor": 50_000, "reason_code_id": reason })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paid}");
    assert_eq!(paid["drawer_open"], "OPENED");
    assert_eq!(paid["paid_out_amount"]["amount_minor"], 50_000);
    assert!(
        paid.get("expected_amount").is_none(),
        "a paid out reveals nothing the close keeps blind: {paid}"
    );
    assert_eq!(
        *recorder.written.lock().expect("the recorder"),
        vec![printer_escpos::escpos::DRAWER_KICK.to_vec()],
        "the drawer opened for the cash to come out"
    );

    let (_, current) = send(app.clone(), &token, "GET", "/api/shifts/current", None).await;
    assert_eq!(
        current["paid_out_amount"]["amount_minor"], 50_000,
        "a reload keeps it"
    );

    let (status, no_pin) = send(
        app.clone(),
        &token,
        "POST",
        "/api/drawer/open",
        Some(json!({ "reason_code_id": reason })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a drawer opened without a sale needs a manager: {no_pin}"
    );
}

#[tokio::test]
async fn underpaying_a_bill_over_http_is_a_conflict() {
    let (app, token) = app().await;
    let table = TableId::new(Ulid::from_u128(701));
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

    // 150k applied against 165k owed does not sum to the total.
    let body = json!({
        "payments": [{
            "method": "PAYMENT_METHOD_CASH",
            "tendered": vnd(150_000),
            "applied_to_bill": vnd(150_000),
        }],
    });
    let (status, _) = send(
        app,
        &token,
        "POST",
        &format!("/api/bills/{bill_id}/settle"),
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn an_unknown_payment_method_is_a_bad_request() {
    let (app, token) = app().await;
    let table = TableId::new(Ulid::from_u128(702));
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

    // An unspecified method is not a real payment: the wire tolerates it, the domain boundary refuses.
    let body = json!({
        "payments": [{
            "method": "PAYMENT_METHOD_UNSPECIFIED",
            "tendered": vnd(165_000),
            "applied_to_bill": vnd(165_000),
        }],
    });
    let (status, _) = send(
        app,
        &token,
        "POST",
        &format!("/api/bills/{bill_id}/settle"),
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// A fee is waived over HTTP (ADR-0159 decision 5): the check marks which fee may be waived, the
/// waive answers with the bill as it now stands, and each refusal answers under a token of its own.
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one bill through every refusal the route makes and the waive that succeeds"
)]
async fn a_fee_is_waived_over_http_and_each_refusal_says_why() {
    let fees: PublishedFees = serde_json::from_str(
        &json!({ "fees": [
            {
                "fee_id": "01JQ0000000000000000000003",
                "code": "SERVICE",
                "display_name": "Service charge",
                "kind": "FEE_KIND_PERCENT",
                "rate": { "numerator": 5, "denominator": 100 },
                "waivable": true,
            },
            {
                "fee_id": "01JQ0000000000000000000004",
                "code": "COVER",
                "display_name": "Cover charge",
                "kind": "FEE_KIND_AMOUNT_PER_BILL",
                "amount": vnd(10_000),
            },
        ] })
        .to_string(),
    )
    .expect("a fees node");
    // The person signed in may waive a fee, so their own code and PIN approve it: a store that does
    // not enforce each person's own set still asks for a holder's PIN, and takes theirs.
    let (app, token) = app_with_config(
        None,
        PermissionSet::EMPTY.with(Permission::WaiveFee),
        PublishedShift::default(),
        fees,
    )
    .await;
    let table = TableId::new(Ulid::from_u128(702));
    send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    let (status, _) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, bill) = send(
        app.clone(),
        &token,
        "POST",
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();

    // 5% of 150,000 and a 10,000 cover, and 10% on 167,500. Only the service charge is waivable.
    let (status, check) = send(
        app.clone(),
        &token,
        "GET",
        &format!("/api/bills/{bill_id}/check"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(check["fee_lines"][0]["code"], "SERVICE", "{check}");
    assert_eq!(check["fee_lines"][0]["waivable"], true, "{check}");
    assert_eq!(check["fee_lines"][1]["waivable"], false, "{check}");
    assert_eq!(check["total_due"], json!(vnd(184_250)));

    let reason = pos_proto::reason_codes::PublishedReasonCodes::framework_default()
        .for_action(pos_proto::reason_codes::ReasonAction::WaiveFee)
        .next()
        .expect("a framework reason for a waive")
        .id
        .to_string();
    let waive = |fee: &str| format!("/api/bills/{bill_id}/fees/{fee}/waive");
    let approved = json!({
        "reason_code_id": reason,
        "approver_code": STAFF_CODE,
        "approver_pin": STAFF_PIN,
    });

    for (uri, body, status, token_expected) in [
        (
            waive("01JQ0000000000000000000003"),
            json!({ "reason_code_id": reason }),
            StatusCode::FORBIDDEN,
            "APPROVAL_REQUIRED",
        ),
        (
            waive("01JQ0000000000000000000004"),
            approved.clone(),
            StatusCode::CONFLICT,
            "FEE_NOT_WAIVABLE",
        ),
        (
            waive("01JQ0000000000000000000009"),
            approved.clone(),
            StatusCode::CONFLICT,
            "FEE_NOT_ON_BILL",
        ),
    ] {
        let (answered, refusal) =
            send_for_reason(app.clone(), &token, "POST", &uri, Some(body)).await;
        assert_eq!(answered, status, "{uri}");
        assert_eq!(refusal.as_deref(), Some(token_expected), "{uri}");
    }
    let (status, _) = send(
        app.clone(),
        &token,
        "POST",
        &waive("not-a-fee"),
        Some(approved.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The cover alone, and 10% on 160,000.
    let (status, waived) = send(
        app.clone(),
        &token,
        "POST",
        &waive("01JQ0000000000000000000003"),
        Some(approved),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{waived}");
    assert_eq!(
        waived["fee_lines"],
        json!([{
            "fee_id": "01JQ0000000000000000000004",
            "code": "COVER",
            "display_name": "Cover charge",
            "amount": vnd(10_000),
            "tax": vnd(1_000),
            "waivable": false,
        }])
    );
    assert_eq!(waived["total_due"], json!(vnd(176_000)));
    let (_, check) = send(
        app.clone(),
        &token,
        "GET",
        &format!("/api/bills/{bill_id}/check"),
        None,
    )
    .await;
    assert_eq!(
        check["total_due"],
        json!(vnd(176_000)),
        "the bill reads as the waive answered"
    );
}
