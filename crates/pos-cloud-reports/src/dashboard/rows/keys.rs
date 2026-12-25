// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which rows a batch of events can touch
//! ([ADR-0305](../../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)
//! decision 2).
//!
//! Deliberately generous and knowing nothing of any one fold, so a fold added later is covered
//! without a change here: every id a payload names may be a kept bill or order, and every business
//! date in the batch, the head or a loaded kept row may be a day a fold reads. A row the folds then
//! create but that was not loaded makes the write conflict, and the pass is redone with every row.

use std::collections::BTreeSet;

use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ulid::Ulid;
use serde_json::Value;

use super::{RollupHead, RollupRows};

/// The kept rows a batch may touch: every id its payloads name, and the orders of the open bills
/// among them, whose lines a settle reads.
#[must_use]
pub fn kept_ids(head: &RollupHead, batch: &[EventEnvelope<RawPayload>]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for event in batch {
        if let Ok(payload) = serde_json::from_str::<Value>(event.data.as_json()) {
            collect(&payload, &mut ids, &|text| {
                text.len() == 26 && text.parse::<Ulid>().is_ok()
            });
        }
    }
    let orders: Vec<String> = ids
        .iter()
        .filter_map(|id| head.open_bills.get(id))
        .flat_map(|bill| bill.parts.iter().map(|(order_id, _)| order_id.clone()))
        .collect();
    ids.extend(orders);
    ids
}

/// The days a batch may touch: its own business dates, and every date the head and the loaded kept
/// rows carry (a bill's settle day, a payment's day, a line's day, a drawer's last close).
#[must_use]
pub fn day_keys(batch: &[EventEnvelope<RawPayload>], loaded: &RollupRows) -> BTreeSet<String> {
    let mut dates: BTreeSet<String> = batch
        .iter()
        .map(|event| event.business_date.to_string())
        .collect();
    let carried = [
        serde_json::to_value(&loaded.head),
        serde_json::to_value(&loaded.bills),
        serde_json::to_value(&loaded.orders),
    ];
    for value in carried.iter().flatten() {
        collect(value, &mut dates, &is_business_date);
    }
    dates
}

fn is_business_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(at, byte)| {
            if at == 4 || at == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

/// Every string in `value`, object keys included, that `wanted` accepts.
fn collect(value: &Value, into: &mut BTreeSet<String>, wanted: &dyn Fn(&str) -> bool) {
    match value {
        Value::String(text) if wanted(text) => {
            into.insert(text.clone());
        }
        Value::Array(items) => {
            for item in items {
                collect(item, into, wanted);
            }
        }
        Value::Object(fields) => {
            for (key, field) in fields {
                if wanted(key) {
                    into.insert(key.clone());
                }
                collect(field, into, wanted);
            }
        }
        _ => {}
    }
}
