// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The print plan and a fired line's planned tickets (ADR-0297). Fake configuration only.

use pos_proto::devices::{DeviceKind, PublishedDevices};
use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::receipt::{PrintBinding, PrintDocumentKind};
use serde_json::{Value, json};

use crate::app::EdgeSession;
use crate::printing::tests::tickets::{a_kitchen, fired_at, oven};
use crate::printing::tests::{device, event_id, recorder, store_id};
use crate::printing::{FiredTicket, PlannedPrint, PlannedTarget, PrintOutcome, plan};
use pos_proto::printing::ReceiptLanguage;

fn bindings(value: Value) -> Vec<PrintBinding> {
    serde_json::from_value(value).expect("bindings")
}

fn tickets(copies: u8) -> Value {
    json!({ "binding_id": "tickets", "when": "sales.order_line.fired",
            "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
            "target": "PRINT_TARGET_LINE_STATION", "copies": copies })
}

fn fired_plan(value: Value, channel: SalesChannel) -> Vec<PlannedPrint> {
    plan(
        &bindings(value),
        EventType::SalesOrderLineFired,
        PrintDocumentKind::KitchenTicket,
        channel,
    )
}

#[test]
fn no_binding_plans_todays_print() {
    assert_eq!(
        fired_plan(json!([]), SalesChannel::DineIn),
        vec![PlannedPrint::default_print()]
    );
    // A binding of another pair leaves this one as it was.
    let receipt = json!([{ "binding_id": "r", "when": "billing.bill.settled",
                           "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
                           "target": "PRINT_TARGET_TILL", "copies": 2 }]);
    assert_eq!(
        fired_plan(receipt, SalesChannel::DineIn),
        vec![PlannedPrint::default_print()]
    );
}

#[test]
fn a_binding_replaces_todays_print_for_its_pair_and_channels() {
    let planned = fired_plan(json!([tickets(2)]), SalesChannel::DineIn);
    assert_eq!(
        planned,
        vec![PlannedPrint {
            binding_id: Some("tickets".to_owned()),
            target: PlannedTarget::LineStation,
            copies: 2,
        }]
    );
    let mut dine_in = tickets(0);
    dine_in["channels"] = json!(["SALES_CHANNEL_DINE_IN"]);
    assert_eq!(
        fired_plan(json!([dine_in.clone()]), SalesChannel::DineIn)[0].copies,
        0
    );
    // An order on a channel no binding covers prints as before.
    assert_eq!(
        fired_plan(json!([dine_in]), SalesChannel::Takeaway),
        vec![PlannedPrint::default_print()]
    );
}

#[test]
fn a_binding_this_release_cannot_read_is_skipped() {
    let mut newer = tickets(3);
    newer["target"] = json!("PRINT_TARGET_RUNNER");
    assert_eq!(
        fired_plan(json!([newer]), SalesChannel::DineIn),
        vec![PlannedPrint::default_print()]
    );
}

#[test]
fn todays_first_copy_keeps_its_job_id_and_every_other_is_its_own_and_stable() {
    let base = event_id(42);
    let today = PlannedPrint::default_print();
    assert_eq!(today.job_id(base, 1), base);
    let bound = &fired_plan(json!([tickets(2)]), SalesChannel::DineIn)[0];
    let (first, second) = (bound.job_id(base, 1), bound.job_id(base, 2));
    assert_ne!(first, base);
    assert_ne!(first, second);
    assert_eq!(bound.job_id(base, 2), second, "the same on a retry");
    assert_eq!(
        first.as_ulid().timestamp_ms(),
        base.as_ulid().timestamp_ms()
    );
}

fn kitchen_with(value: Value) -> EdgeSession {
    let mut session = a_kitchen(None, ReceiptLanguage::English, ReceiptLanguage::English);
    session.receipt.print_bindings = bindings(value);
    session
}

async fn print(session: &EdgeSession) -> (PrintOutcome, usize) {
    let (printers, recorder) = recorder(true);
    let fired = fired_at(oven(), Vec::new());
    let outcome = printers
        .print_planned_tickets(
            session,
            &FiredTicket {
                store_id: store_id(),
                job_id: event_id(7),
                reference: "A1",
                fired: &fired,
                note: None,
                channel: SalesChannel::DineIn,
            },
        )
        .await;
    let written = recorder.written.lock().expect("the recorder").len();
    (outcome, written)
}

#[tokio::test]
async fn with_no_binding_one_ticket_prints_as_before() {
    assert_eq!(
        print(&kitchen_with(json!([]))).await,
        (PrintOutcome::Printed, 1)
    );
}

#[tokio::test]
async fn two_copies_print_two_tickets_and_none_prints_none() {
    assert_eq!(
        print(&kitchen_with(json!([tickets(2)]))).await,
        (PrintOutcome::Printed, 2)
    );
    assert_eq!(
        print(&kitchen_with(json!([tickets(0)]))).await,
        (PrintOutcome::NoPrinter, 0)
    );
}

#[tokio::test]
async fn a_named_printer_prints_there_and_one_not_published_reports_no_printer() {
    let mut session = kitchen_with(json!([
        tickets(1),
        { "binding_id": "pass", "when": "sales.order_line.fired",
          "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
          "target": "PRINT_TARGET_PRINTER", "device_id": "00000000000000000000000009",
          "copies": 1 }
    ]));
    let mut devices = session.devices.devices().to_vec();
    devices.push(device(9, DeviceKind::Printer, None));
    session.devices = PublishedDevices::new(devices);
    assert_eq!(print(&session).await, (PrintOutcome::Printed, 2));

    session.devices = PublishedDevices::new(session.devices.devices()[..1].to_vec());
    assert_eq!(print(&session).await, (PrintOutcome::NoPrinter, 1));
}
