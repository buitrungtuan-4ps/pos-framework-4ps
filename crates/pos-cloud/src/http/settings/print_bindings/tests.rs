// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A binding's station or printer against one store's plan and devices. Fake identifiers only.

use pos_proto::devices::PublishedDevices;
use pos_proto::floor::StationPlan;
use pos_proto::receipt::PrintBinding;
use serde_json::{Value, json};

use super::{Unprintable, unprintable};

const OVEN: &str = "01J0000000000000000000ST01";
const ELSEWHERE: &str = "01J0000000000000000000ST09";
const COUNTER: &str = "01J0000000000000000000PR01";
const OVEN_PRINTER: &str = "01J0000000000000000000PR02";

fn store() -> (StationPlan, PublishedDevices) {
    let plan = serde_json::from_value(json!({
        "stations": [{ "station_id": OVEN, "name": "Oven" }]
    }))
    .expect("a plan");
    let printer = |id: &str, station: Option<&str>| {
        let mut device = json!({
            "device_id": id, "kind": "DEVICE_KIND_PRINTER",
            "connection": "DEVICE_CONNECTION_NETWORK", "address": "192.0.2.10:9100",
            "name": "Printer"
        });
        if let (Some(station), Some(object)) = (station, device.as_object_mut()) {
            object.insert("station_id".to_owned(), json!(station));
        }
        device
    };
    let devices = serde_json::from_value(json!({
        "devices": [printer(COUNTER, None), printer(OVEN_PRINTER, Some(OVEN))]
    }))
    .expect("devices");
    (plan, devices)
}

fn binding(kind: &str, target: &str, field: &str, id: &str) -> PrintBinding {
    let when = if kind.ends_with("PRE_BILL") {
        "billing.check.printed"
    } else {
        "sales.order_line.fired"
    };
    let mut value: Value = json!({
        "binding_id": "b", "when": when, "document_kind": kind, "target": target, "copies": 1
    });
    if let Some(object) = value.as_object_mut() {
        object.insert(field.to_owned(), json!(id));
    }
    serde_json::from_value(value).expect("a binding")
}

#[test]
fn a_station_or_printer_the_store_publishes_is_taken() {
    let (plan, devices) = store();
    let cases = [
        binding(
            "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
            "PRINT_TARGET_STATION",
            "station_id",
            OVEN,
        ),
        binding(
            "PRINT_DOCUMENT_KIND_ORDER_CHECK",
            "PRINT_TARGET_PRINTER",
            "device_id",
            OVEN_PRINTER,
        ),
        binding(
            "PRINT_DOCUMENT_KIND_PRE_BILL",
            "PRINT_TARGET_PRINTER",
            "device_id",
            COUNTER,
        ),
    ];
    for case in cases {
        assert_eq!(unprintable(&case, &plan, &devices), None, "{case:?}");
    }
}

#[test]
fn a_station_or_printer_the_store_does_not_publish_is_refused() {
    let (plan, devices) = store();
    let station = binding(
        "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
        "PRINT_TARGET_STATION",
        "station_id",
        ELSEWHERE,
    );
    assert_eq!(
        unprintable(&station, &plan, &devices),
        Some(Unprintable::Unknown)
    );
    // A station's id is not a printer's.
    let printer = binding(
        "PRINT_DOCUMENT_KIND_PRE_BILL",
        "PRINT_TARGET_PRINTER",
        "device_id",
        OVEN,
    );
    assert_eq!(
        unprintable(&printer, &plan, &devices),
        Some(Unprintable::Unknown)
    );
}

#[test]
fn guest_paper_is_refused_at_a_stations_printer() {
    let (plan, devices) = store();
    let bill_check = binding(
        "PRINT_DOCUMENT_KIND_PRE_BILL",
        "PRINT_TARGET_PRINTER",
        "device_id",
        OVEN_PRINTER,
    );
    assert_eq!(
        unprintable(&bill_check, &plan, &devices),
        Some(Unprintable::StationPrinter)
    );
}
