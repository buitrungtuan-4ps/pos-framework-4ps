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
use crate::printing::{
    FiredTicket, PlannedOutcome, PlannedPrint, PlannedTarget, PrintOutcome, SettledReceipt,
    TillPrinting, plan,
};
use pos_proto::printing::{PaperLanguage, ReceiptLanguage};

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
            template_id: None,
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
    let mut session = a_kitchen(
        None,
        ReceiptLanguage::In(PaperLanguage::EN),
        ReceiptLanguage::In(PaperLanguage::EN),
    );
    session.receipt.print_bindings = bindings(value);
    session
}

async fn print(session: &EdgeSession) -> (PrintOutcome, usize) {
    let (outcome, written) = print_written(session).await;
    (outcome, written.len())
}

async fn print_written(session: &EdgeSession) -> (PrintOutcome, Vec<Vec<u8>>) {
    let (printers, recorder) = recorder(true);
    let fired = fired_at(oven(), Vec::new());
    let grid = pos_edge_app::labels::LabelGrid::bounded(
        [(
            "ticket.footer.call_pass".to_owned(),
            [("en".to_owned(), "CALL THE PASS".to_owned())].into(),
        )]
        .into(),
    )
    .expect("a small grid");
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
                grid: &grid,
            },
        )
        .await;
    let written = recorder.written.lock().expect("the recorder").clone();
    (outcome, written)
}

/// ADR-0297 decision 2: a binding's named template prints its lines on the ticket; one the store
/// does not hold for kitchen tickets prints the ticket as before.
#[tokio::test]
async fn a_named_template_prints_its_lines_and_a_missing_one_prints_as_before() {
    let mut named = tickets(1);
    named["template_id"] = json!("kitchen_big");
    let mut session = kitchen_with(json!([named]));
    let (_, plain) = print_written(&session).await;
    assert!(!contains(&plain[0], b"CALL THE PASS"), "no template held");

    session.receipt.document_templates = serde_json::from_value(json!([
        { "template_id": "kitchen_big", "document_kind": "PRINT_DOCUMENT_KIND_ORDER_CHECK",
          "footer_keys": ["ticket.footer.call_pass"] }
    ]))
    .expect("templates");
    let (_, other_kind) = print_written(&session).await;
    assert_eq!(
        other_kind, plain,
        "a template of another kind is not the ticket's"
    );

    session.receipt.document_templates[0].document_kind =
        pos_proto::wire_enum::Open::from_known(PrintDocumentKind::KitchenTicket);
    let (outcome, templated) = print_written(&session).await;
    assert_eq!(outcome, PrintOutcome::Printed);
    assert!(contains(&templated[0], b"CALL THE PASS"));
    assert!(
        contains(&templated[0], b"A1"),
        "the ticket's own body still prints"
    );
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

fn a_counter(value: Value) -> EdgeSession {
    EdgeSession {
        devices: PublishedDevices::new(vec![
            device(3, DeviceKind::Printer, None),
            device(9, DeviceKind::Printer, None),
            device(10, DeviceKind::Printer, Some(oven())),
        ]),
        receipt: pos_proto::receipt::PublishedReceipt {
            print_bindings: bindings(value),
            ..Default::default()
        },
        ..EdgeSession::bootstrap()
    }
}

async fn settle(session: &EdgeSession) -> (Vec<PlannedOutcome>, Vec<Vec<u8>>) {
    let (printers, recorder) = recorder(true);
    let totals = crate::printing::tests::totals_of(pos_proto::money::Money::new(
        pos_proto::money::CurrencyCode::VND,
        90_000,
    ));
    let receipt = SettledReceipt {
        store_id: store_id(),
        bill_id: pos_proto::ids::BillId::new(pos_proto::ulid::Ulid::from_u128(77)),
        job_id: event_id(77),
        receipt: (41, None),
        lines: &[],
        totals: &totals,
        buyer: None,
        templates: (None, None),
        channel: SalesChannel::DineIn,
        printed_time: pos_proto::time::Timestamp::from_milliseconds_since_epoch(1_700_000_000_000)
            .expect("a time"),
    };
    let papers = printers
        .print_planned_receipts(session, &TillPrinting::STORE, &receipt)
        .await;
    let written = recorder.written.lock().expect("the recorder").clone();
    (papers, written)
}

fn contains(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

#[tokio::test]
async fn with_no_binding_the_one_receipt_prints_as_before() {
    let (papers, written) = settle(&a_counter(json!([]))).await;
    assert_eq!(
        papers,
        vec![PlannedOutcome {
            binding_id: None,
            copy: 1,
            outcome: PrintOutcome::Printed
        }]
    );
    assert_eq!(written.len(), 1);
    assert!(!contains(&written[0], b"COPY"));
}

#[tokio::test]
async fn copies_and_a_second_printer_print_the_original_then_marked_copies() {
    let session = a_counter(json!([
        { "binding_id": "twice", "when": "billing.bill.settled",
          "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT", "target": "PRINT_TARGET_TILL",
          "copies": 2 },
        { "binding_id": "bar", "when": "billing.bill.settled",
          "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT", "target": "PRINT_TARGET_PRINTER",
          "device_id": "0000000000000000000000000S", "copies": 1 }
    ]));
    // The bar's printer is device 9: its id spelled as the fixture spells it.
    let mut session = session;
    session.receipt.print_bindings[1].device_id = Some(pos_proto::ids::DeviceId::new(
        pos_proto::ulid::Ulid::from_u128(9),
    ));
    let (papers, written) = settle(&session).await;
    let ids: Vec<(Option<&str>, u8)> = papers
        .iter()
        .map(|paper| (paper.binding_id.as_deref(), paper.copy))
        .collect();
    assert_eq!(
        ids,
        vec![(Some("twice"), 1), (Some("twice"), 2), (Some("bar"), 1)]
    );
    assert!(
        papers
            .iter()
            .all(|paper| paper.outcome == PrintOutcome::Printed)
    );
    assert_eq!(written.len(), 3);
    assert!(
        !contains(&written[0], b"COPY"),
        "the first paper is the original"
    );
    assert!(contains(&written[1], b"COPY") && contains(&written[2], b"COPY"));
}

#[tokio::test]
async fn a_receipt_never_prints_at_a_stations_printer() {
    let mut session = a_counter(json!([
        { "binding_id": "kitchen", "when": "billing.bill.settled",
          "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT", "target": "PRINT_TARGET_PRINTER",
          "device_id": "0000000000000000000000000S", "copies": 1 }
    ]));
    session.receipt.print_bindings[0].device_id = Some(pos_proto::ids::DeviceId::new(
        pos_proto::ulid::Ulid::from_u128(10),
    ));
    let (papers, written) = settle(&session).await;
    assert_eq!(papers[0].outcome, PrintOutcome::NoPrinter);
    assert!(written.is_empty());
}
