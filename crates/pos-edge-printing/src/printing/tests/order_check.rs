// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order check's layout, golden, and how a fire's lines are grouped under their stations
//! (ADR-0297 decision 1). Fake menu and stations only.

use pos_ports::printer::{PrintBlock, PrintDocument};
use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::printing::ReceiptLanguage;
use pos_proto::quantity::Quantity;
use pos_proto::receipt::PrintDocumentKind;

use crate::app::FiredLine;
use crate::line_notes::NoteText;
use crate::paper_labels::{ENGLISH, VIETNAMESE};
use crate::printing::tests::station;
use crate::printing::tests::tickets::{a_kitchen, cheese, fired_at, grill, herbs, oven};
use crate::printing::{order_check_document, order_check_stations, plan};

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
    let session = a_kitchen(None, ReceiptLanguage::English, ReceiptLanguage::English);
    let (fired, _) = a_fire();
    let stations = order_check_stations(&session, &[(&fired[1], None)], Some("en"));
    let document = order_check_document("K2Q9XZ", None, &stations, &ENGLISH);
    assert_eq!(
        layout(&document),
        "CB.|ORDER CHECK\n.B2|#K2Q9XZ\n~feed 1\n.B.|[Grill]\n.B.|1 x Phô mai\n~cut"
    );
}

#[test]
fn a_station_the_plan_does_not_name_prints_its_identifier() {
    let session = a_kitchen(None, ReceiptLanguage::English, ReceiptLanguage::English);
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
