// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order check's layout, golden, and how a fire's lines are grouped under their stations
//! (ADR-0297 decision 1). Fake menu and stations only.

use pos_ports::printer::{PrintBlock, PrintDocument};
use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::printing::{PaperLanguage, ReceiptLanguage};
use pos_proto::quantity::Quantity;
use pos_proto::receipt::PrintDocumentKind;

use pos_proto::devices::{DeviceKind, PublishedDevices};
use pos_proto::ids::{DeviceId, MenuItemId};
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use crate::app::{EdgeSession, FiredLine};
use crate::line_notes::NoteText;
use crate::paper_labels::{ENGLISH, JAPANESE, VIETNAMESE};
use crate::printing::tests::agents::{claimable, with_agent_lane};
use crate::printing::tests::store_id;
use crate::printing::tests::tickets::{a_kitchen, cheese, fired_at, grill, herbs, oven};
use crate::printing::tests::{device, device_via_agent, event_id, lines_of, recorder, station};
use crate::printing::{
    FiredOrder, PrintOutcome, Printers, TillPrinting, order_check_document, order_check_stations,
    plan,
};

/// The document as one string, a block a line: `C`entred, `B`old and `2`x flags, then the text.
fn layout(document: &PrintDocument) -> String {
    let flag = |on: bool, mark: char| if on { mark } else { '.' };
    document
        .blocks
        .iter()
        .map(|block| match block {
            PrintBlock::Text { line, style } => format!(
                "{}{}{}|{line}",
                flag(style.centred, 'C'),
                flag(style.emphasised, 'B'),
                flag(style.double_size, '2'),
            ),
            PrintBlock::Feed { lines } => format!("~feed {lines}"),
            PrintBlock::Cut => "~cut".to_owned(),
            other => format!("~{other:?}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One fire at table T4: the pork with herbs and a note at the oven, the cheese at the grill, and
/// a second pork at the oven, which joins the oven's first.
fn a_fire() -> (Vec<FiredLine>, NoteText) {
    let cheese_line = FiredLine {
        menu_item_id: cheese(),
        quantity: Quantity::ONE,
        ..fired_at(grill(), Vec::new())
    };
    let note = NoteText::parse(Some("no peanuts"))
        .ok()
        .flatten()
        .expect("a note");
    let fired = vec![
        fired_at(oven(), vec![herbs()]),
        cheese_line,
        fired_at(oven(), Vec::new()),
    ];
    (fired, note)
}

const GOLDEN_VI: &str = "\
CB.|PHIẾU GỌI MÓN
.B2|T4
.B.|#K2Q9XZ
~feed 1
.B.|[Oven]
.B.|2 x Bún chả
...|  + Thêm rau
.B.|  ! no peanuts
.B.|2 x Bún chả
~feed 1
.B.|[Grill]
.B.|1 x Phô mai
~cut";

#[test]
fn an_order_check_lists_the_whole_fire_under_each_station_with_no_price() {
    let session = a_kitchen(
        Some("vi"),
        ReceiptLanguage::Display,
        ReceiptLanguage::Display,
    );
    let (fired, note) = a_fire();
    let lines = [
        (&fired[0], Some(&note)),
        (&fired[1], None),
        (&fired[2], None),
    ];
    let stations = order_check_stations(&session, &lines, Some("vi"));
    let document = order_check_document("K2Q9XZ", Some("T4"), &stations, &VIETNAMESE);
    assert_eq!(layout(&document), GOLDEN_VI);
}

#[test]
fn an_order_with_no_table_leads_with_its_reference_in_english() {
    let session = a_kitchen(
        None,
        ReceiptLanguage::In(PaperLanguage::EN),
        ReceiptLanguage::In(PaperLanguage::EN),
    );
    let (fired, _) = a_fire();
    let stations = order_check_stations(&session, &[(&fired[1], None)], Some("en"));
    let document = order_check_document("K2Q9XZ", None, &stations, &ENGLISH);
    assert_eq!(
        layout(&document),
        "CB.|ORDER CHECK\n.B2|#K2Q9XZ\n~feed 1\n.B.|[Grill]\n.B.|1 x Phô mai\n~cut"
    );
}

#[test]
fn a_japanese_order_check_is_headed_in_japanese() {
    let session = a_kitchen(
        Some("ja"),
        ReceiptLanguage::Display,
        ReceiptLanguage::Display,
    );
    let (fired, _) = a_fire();
    let stations = order_check_stations(&session, &[(&fired[1], None)], Some("ja"));
    let document = order_check_document("K2Q9XZ", Some("T4"), &stations, &JAPANESE);
    assert_eq!(
        layout(&document),
        "CB.|注文確認\n.B2|T4\n.B.|#K2Q9XZ\n~feed 1\n.B.|[Grill]\n.B.|1 x Phô mai\n~cut"
    );
}

#[test]
fn a_station_the_plan_does_not_name_prints_its_identifier() {
    let session = a_kitchen(
        None,
        ReceiptLanguage::In(PaperLanguage::EN),
        ReceiptLanguage::In(PaperLanguage::EN),
    );
    let unknown = station(9);
    let fired = fired_at(unknown, Vec::new());
    let stations = order_check_stations(&session, &[(&fired, None)], None);
    assert_eq!(stations[0].station, unknown.to_string());
}

#[test]
fn a_store_with_no_binding_plans_no_order_check() {
    assert!(
        plan(
            &[],
            EventType::SalesOrderLineFired,
            PrintDocumentKind::OrderCheck,
            SalesChannel::DineIn,
        )
        .is_empty()
    );
}

/// A kitchen in English whose store binds `value`, with a counter printer (device 9) beside the
/// oven's.
fn bound(value: Value) -> EdgeSession {
    let mut session = a_kitchen(
        None,
        ReceiptLanguage::In(PaperLanguage::EN),
        ReceiptLanguage::In(PaperLanguage::EN),
    );
    session.receipt.print_bindings = serde_json::from_value(value).expect("bindings");
    let mut devices = session.devices.devices().to_vec();
    devices.push(device(9, DeviceKind::Printer, None));
    session.devices = PublishedDevices::new(devices);
    session
}

fn check(target: &str, copies: u8) -> Value {
    json!({ "binding_id": "pass", "when": "sales.order_line.fired",
            "document_kind": "PRINT_DOCUMENT_KIND_ORDER_CHECK", "target": target,
            "copies": copies })
}

/// Prints the fire at the oven and the grill through `printers`. The dish is one the menu does not
/// name, so it prints its ASCII identifier on a box with no fonts.
async fn print_fire(printers: &Printers, session: &EdgeSession) -> Option<PrintOutcome> {
    let unnamed = |at| FiredLine {
        menu_item_id: MenuItemId::new(Ulid::from_u128(99)),
        ..fired_at(at, Vec::new())
    };
    let (oven_line, grill_line) = (unnamed(oven()), unnamed(grill()));
    let lines = [(&oven_line, None), (&grill_line, None)];
    let order = FiredOrder {
        store_id: store_id(),
        job_id: event_id(21),
        reference: "K2Q9XZ",
        table: Some("T4"),
        lines: &lines,
        channel: SalesChannel::DineIn,
    };
    printers
        .print_planned_order_check(session, &TillPrinting::STORE, &order)
        .await
}

#[tokio::test]
async fn with_no_binding_no_order_check_prints() {
    let (printers, recorder) = recorder(true);
    assert_eq!(print_fire(&printers, &bound(json!([]))).await, None);
    assert_eq!(
        print_fire(&printers, &bound(json!([check("PRINT_TARGET_TILL", 0)]))).await,
        None
    );
    assert!(recorder.written.lock().expect("the recorder").is_empty());
}

#[tokio::test]
async fn a_pass_binding_prints_one_slip_per_copy_at_the_till_a_station_or_a_printer() {
    let at_printer = |seed: u128| {
        let mut binding = check("PRINT_TARGET_PRINTER", 1);
        binding["device_id"] = json!(DeviceId::new(Ulid::from_u128(seed)).to_string());
        binding
    };
    // The grill has no printer and fails over to the oven's.
    let mut at_grill = check("PRINT_TARGET_STATION", 1);
    at_grill["station_id"] = json!(grill().to_string());
    for (binding, outcome, written) in [
        (check("PRINT_TARGET_TILL", 2), PrintOutcome::Printed, 2),
        (at_printer(9), PrintOutcome::Printed, 1),
        (at_grill, PrintOutcome::Printed, 1),
        // A printer the store does not publish prints nothing.
        (at_printer(77), PrintOutcome::NoPrinter, 0),
    ] {
        let (printers, recorder) = recorder(true);
        let printed = print_fire(&printers, &bound(json!([binding]))).await;
        assert_eq!(printed, Some(outcome));
        let jobs = recorder.written.lock().expect("the recorder").len();
        assert_eq!(jobs, written);
    }
}

#[tokio::test]
async fn a_retried_fire_queues_each_copy_once_with_every_station_on_it() {
    use crate::print_queue::PrintQueue as _;
    let (printers, _recorder, lane) = with_agent_lane(Some(0)).await;
    let mut session = bound(json!([check("PRINT_TARGET_TILL", 2)]));
    session.devices = PublishedDevices::new(vec![device_via_agent(9, None, lane.agent)]);
    for _ in 0..2 {
        assert_eq!(
            print_fire(&printers, &session).await,
            Some(PrintOutcome::QueuedToAgent)
        );
    }
    // The agent takes one job per printer at a time; acknowledge each to reach the next.
    let mut queued = Vec::new();
    for _ in 0..4 {
        let Some(claimed) = claimable(&lane).await.pop() else {
            break;
        };
        lane.queue
            .acknowledge(claimed.job.job_id, lane.agent)
            .await
            .expect("acknowledged");
        queued.push(claimed);
    }
    assert_eq!(queued.len(), 2, "two copies, each once");
    assert_ne!(queued[0].job.job_id, queued[1].job.job_id);
    let lines = lines_of(&queued[0].job.document);
    assert_eq!(lines[..3], ["ORDER CHECK", "T4", "#K2Q9XZ"]);
    assert!(lines.contains(&"[Oven]") && lines.contains(&"[Grill]"));
}
