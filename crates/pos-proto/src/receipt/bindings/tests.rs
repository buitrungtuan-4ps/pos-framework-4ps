// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use serde_json::{Value, json};

use super::{
    BINDINGS_MAX, BindingRefusal, COPIES_MAX, PrintBinding, PrintDocumentKind, PrintTarget,
    check_print_bindings, targets_for,
};
use crate::enums::SalesChannel;
use crate::events::EventType;
use crate::receipt::PublishedReceipt;

/// Fake identifiers only.
const STATION: &str = "01J0000000000000000000ST01";
const PRINTER: &str = "01J0000000000000000000PR01";

fn ticket(binding_id: &str, copies: u8) -> Value {
    json!({
        "binding_id": binding_id,
        "when": "sales.order_line.fired",
        "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
        "target": "PRINT_TARGET_LINE_STATION",
        "copies": copies
    })
}

fn with(mut binding: Value, field: &str, value: Value) -> Value {
    if let Some(object) = binding.as_object_mut() {
        object.insert(field.to_owned(), value);
    }
    binding
}

fn refusal(value: &Value) -> Option<BindingRefusal> {
    check_print_bindings(value).err()
}

#[test]
fn a_node_without_bindings_prints_as_before_and_writes_nothing_new() {
    let node: PublishedReceipt = serde_json::from_str("{}").expect("an empty node parses");
    assert!(node.print_bindings.is_empty());
    assert_eq!(serde_json::to_string(&node).expect("serialise"), "{}");
    assert_eq!(check_print_bindings(&json!([])), Ok(Vec::new()));
}

#[test]
fn copies_and_a_second_printer_are_taken() {
    let value = json!([
        ticket("tickets_twice", 2),
        {
            "binding_id": "bill_check_at_bar",
            "when": "billing.check.printed",
            "document_kind": "PRINT_DOCUMENT_KIND_PRE_BILL",
            "target": "PRINT_TARGET_PRINTER",
            "device_id": PRINTER,
            "copies": 1,
            "channels": ["SALES_CHANNEL_DINE_IN"]
        },
        {
            "binding_id": "order_check_at_pass",
            "when": "sales.order_line.fired",
            "document_kind": "PRINT_DOCUMENT_KIND_ORDER_CHECK",
            "target": "PRINT_TARGET_STATION",
            "station_id": STATION,
            "copies": 1
        }
    ]);
    let bindings = check_print_bindings(&value).expect("taken");
    let [tickets, bill_check, _] = bindings.as_slice() else {
        panic!("three bindings, read {bindings:?}");
    };
    assert_eq!(tickets.event(), Some(EventType::SalesOrderLineFired));
    assert_eq!(tickets.copies, 2);
    assert!(tickets.covers(SalesChannel::Takeaway));
    assert!(bill_check.covers(SalesChannel::DineIn));
    assert!(!bill_check.covers(SalesChannel::Takeaway));
    assert!(!bill_check.covers(SalesChannel::Unspecified));
    let node: PublishedReceipt =
        serde_json::from_value(json!({ "print_bindings": value })).expect("the node parses");
    assert_eq!(node.print_bindings, bindings);
}

#[test]
fn a_pair_outside_the_table_is_refused() {
    let receipt_on_fire = with(
        ticket("r", 1),
        "document_kind",
        json!("PRINT_DOCUMENT_KIND_RECEIPT"),
    );
    assert_eq!(
        refusal(&json!([receipt_on_fire])),
        Some(BindingRefusal::NotPrintable)
    );
    // A published event the table does not bind is refused as well.
    let on_voided_line = with(ticket("v", 1), "when", json!("sales.order_line.voided"));
    assert_eq!(
        refusal(&json!([on_voided_line])),
        Some(BindingRefusal::NotPrintable)
    );
}

#[test]
fn guest_paper_never_prints_at_a_station() {
    for target in ["PRINT_TARGET_STATION", "PRINT_TARGET_LINE_STATION"] {
        let mut receipt = json!({
            "binding_id": "receipt_in_kitchen",
            "when": "billing.bill.settled",
            "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
            "target": target,
            "copies": 1
        });
        if target == "PRINT_TARGET_STATION" {
            receipt = with(receipt, "station_id", json!(STATION));
        }
        assert_eq!(
            refusal(&json!([receipt])),
            Some(BindingRefusal::NotPrintable),
            "{target}"
        );
    }
    for (event, kind) in [
        (EventType::BillingBillSettled, PrintDocumentKind::Receipt),
        (EventType::BillingCheckPrinted, PrintDocumentKind::PreBill),
        (EventType::BillingBillVoided, PrintDocumentKind::VoidSlip),
        (EventType::SalesOrderOpened, PrintDocumentKind::DeliverySlip),
    ] {
        let targets = targets_for(event, kind).expect("in the table");
        assert!(!targets.contains(&PrintTarget::Station), "{kind}");
        assert!(!targets.contains(&PrintTarget::LineStation), "{kind}");
    }
}

#[test]
fn a_target_names_exactly_what_it_takes() {
    let station_without_id = with(ticket("s", 1), "target", json!("PRINT_TARGET_STATION"));
    assert_eq!(
        refusal(&json!([station_without_id])),
        Some(BindingRefusal::NotPrintable)
    );
    let line_station_with_printer = with(ticket("p", 1), "device_id", json!(PRINTER));
    assert_eq!(
        refusal(&json!([line_station_with_printer])),
        Some(BindingRefusal::NotPrintable)
    );
    let printer = with(
        with(ticket("p", 1), "target", json!("PRINT_TARGET_PRINTER")),
        "device_id",
        json!(PRINTER),
    );
    assert!(check_print_bindings(&json!([printer])).is_ok());
}

#[test]
fn a_document_another_setting_switches_off_cannot_be_bound_to_none() {
    let no_receipt = json!({
        "binding_id": "no_receipt",
        "when": "billing.bill.settled",
        "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
        "target": "PRINT_TARGET_TILL",
        "copies": 0
    });
    assert_eq!(
        refusal(&json!([no_receipt])),
        Some(BindingRefusal::SwitchedElsewhere)
    );
    let no_report = json!({
        "binding_id": "no_report",
        "when": "cash.shift.closed",
        "document_kind": "PRINT_DOCUMENT_KIND_SHIFT_REPORT",
        "target": "PRINT_TARGET_TILL",
        "copies": 0
    });
    assert_eq!(
        refusal(&json!([no_report])),
        Some(BindingRefusal::SwitchedElsewhere)
    );
    // A kitchen ticket has no other switch: none turns its default off.
    assert!(check_print_bindings(&json!([ticket("no_tickets", 0)])).is_ok());
}

#[test]
fn a_template_is_named_only_for_a_kind_that_prints_one() {
    let named = with(ticket("t", 1), "template_id", json!("kitchen_big"));
    let bindings = check_print_bindings(&json!([named])).expect("a kitchen ticket takes one");
    assert_eq!(
        bindings
            .first()
            .and_then(|binding| binding.template_id.as_deref()),
        Some("kitchen_big")
    );
    let check = json!({
        "binding_id": "check", "when": "billing.check.printed",
        "document_kind": "PRINT_DOCUMENT_KIND_PRE_BILL", "target": "PRINT_TARGET_TILL",
        "copies": 1, "template_id": "bill_big"
    });
    assert_eq!(
        refusal(&json!([check])),
        Some(BindingRefusal::NamesATemplate)
    );
    let badly_named = with(ticket("t", 1), "template_id", json!("Kitchen Big"));
    assert_eq!(
        refusal(&json!([badly_named])),
        Some(BindingRefusal::NotABinding)
    );
}

#[test]
fn the_limits_hold() {
    assert_eq!(
        refusal(&json!([ticket("many", COPIES_MAX + 1)])),
        Some(BindingRefusal::OverLimit)
    );
    let too_many: Vec<Value> = (0..=BINDINGS_MAX)
        .map(|index| ticket(&format!("b{index}"), 1))
        .collect();
    assert_eq!(
        refusal(&Value::Array(too_many)),
        Some(BindingRefusal::OverLimit)
    );
}

#[test]
fn a_malformed_binding_is_refused() {
    let cases = [
        json!({}),
        json!([ticket("same", 1), ticket("same", 2)]),
        json!([ticket("Upper", 1)]),
        json!([ticket("", 1)]),
        json!([with(ticket("x", 1), "note", json!("free text"))]),
        json!([with(ticket("x", 1), "when", json!("sales.no_such.event"))]),
        json!([with(
            ticket("x", 1),
            "document_kind",
            json!("PRINT_DOCUMENT_KIND_LOGO")
        )]),
        json!([with(
            ticket("x", 1),
            "target",
            json!("PRINT_TARGET_UNSPECIFIED")
        )]),
        json!([with(ticket("x", 1), "copies", json!(-1))]),
        json!([with(
            ticket("x", 1),
            "channels",
            json!(["SALES_CHANNEL_QR", "SALES_CHANNEL_QR"])
        )]),
        json!([with(
            ticket("x", 1),
            "channels",
            json!(["SALES_CHANNEL_MOON"])
        )]),
    ];
    for case in cases {
        assert_eq!(refusal(&case), Some(BindingRefusal::NotABinding), "{case}");
    }
}

#[test]
fn a_binding_from_a_newer_release_still_parses_on_the_edge() {
    let newer = json!({
        "binding_id": "newer",
        "when": "sales.order_line.recooked",
        "document_kind": "PRINT_DOCUMENT_KIND_VOID_TICKET",
        "target": "PRINT_TARGET_RUNNER",
        "copies": 1,
        "hint": "a field this release does not know"
    });
    let binding: PrintBinding = serde_json::from_value(newer).expect("parses");
    assert!(binding.document_kind.is_unrecognised());
    assert!(binding.target.is_unrecognised());
    assert_eq!(binding.event(), None);
}
