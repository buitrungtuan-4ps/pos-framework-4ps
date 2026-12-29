// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The product mix's sold figures (ADR-0261 decision 3), folded beside revenue. Fake data only.

use std::collections::BTreeMap;

use pos_contract_tests::fixtures;
use pos_proto::envelope::{EventEnvelope, EventTypeRef, RawPayload};
use pos_proto::events::EventType;
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{KeptSold, fold_sold};
use crate::dashboard::mix::{KeptLines, fold_line_updates};
use crate::dashboard::rollup::fold_revenue;
use crate::dashboard::voids::{KeptBills, fold_voids};
use crate::types::DailyRevenue;

const PIZZA: u128 = 0x9A;
const TEA: u128 = 0x7EA;

fn id(n: u128) -> String {
    Ulid::from_u128(n).to_string()
}

fn money(minor: i64) -> Value {
    json!({ "currency_code": "VND", "amount_minor": minor })
}

fn event(kind: EventType, data: &Value) -> EventEnvelope<RawPayload> {
    let mut base = fixtures::activations(StoreId::new(Ulid::from_u128(1)), 1, 1).remove(0);
    base.event_type = EventTypeRef::from_known(kind);
    base.data = RawPayload::encode(data).expect("encode");
    base
}

fn added(order: u128, line: u128, item: u128, qty: i64, total: i64) -> EventEnvelope<RawPayload> {
    event(
        EventType::SalesOrderLineAdded,
        &json!({
            "order_id": id(order), "order_line_id": id(line), "menu_item_id": id(item),
            "display_name": if item == PIZZA { "Pizza (demo)" } else { "Iced tea (demo)" },
            "quantity": { "milli": qty * 1000 }, "unit_price": money(total / qty),
            "line_total": money(total), "tax_class_id": id(5),
            "tax_rate": { "numerator": 8, "denominator": 100 },
            "seat": null, "course_id": null, "note_present": false,
        }),
    )
}

fn line_voided(order: u128, line: u128) -> EventEnvelope<RawPayload> {
    event(
        EventType::SalesOrderLineVoided,
        &json!({ "order_id": id(order), "order_line_id": id(line),
                 "reason_code_id": id(77), "was_fired": false }),
    )
}

fn bill(bill: u128, order: u128, lines: &[u128]) -> EventEnvelope<RawPayload> {
    let lines: Vec<String> = lines.iter().map(|line| id(*line)).collect();
    event(
        EventType::BillingBillOpened,
        &json!({ "bill_id": id(bill), "order_id": id(order), "order_line_ids": lines, "tax_terms": fixtures::bill_tax_terms() }),
    )
}

fn settled(bill: u128, total: i64) -> EventEnvelope<RawPayload> {
    event(
        EventType::BillingBillSettled,
        &json!({
            "bill_id": id(bill), "receipt_number": 1, "subtotal": money(total),
            "reduction_total": money(0), "service_charge": money(0), "tax_total": money(0),
            "rounding_adjustment": money(0), "total_due": money(total),
        }),
    )
}

fn voided(bill: u128) -> EventEnvelope<RawPayload> {
    event(
        EventType::BillingBillVoided,
        &json!({ "bill_id": id(bill), "reason_code_id": id(77) }),
    )
}

fn fold(events: &[EventEnvelope<RawPayload>]) -> DailyRevenue {
    crate::dashboard::rows::tests::assert_rows_agree(events);
    let (mut revenue, mut cash) = (BTreeMap::new(), BTreeMap::new());
    let (mut lines, mut sold, mut voids) = (
        KeptLines::default(),
        KeptSold::default(),
        KeptBills::default(),
    );
    for event in events {
        fold_revenue(&mut revenue, event);
        fold_line_updates(&mut lines, &mut revenue, event);
        fold_sold(&mut sold, &lines, &mut revenue, event);
        fold_voids(&mut voids, &mut revenue, &mut cash, event);
    }
    revenue.into_values().next().expect("one day")
}

/// (ordered qty, ordered value, sold qty, sold value) of `item`, in whole units.
fn figures(day: &DailyRevenue, item: u128) -> (i64, i64, i64, i64) {
    let mix = &day.by_item[&id(item)];
    (
        mix.ordered_qty_milli / 1000,
        mix.ordered_value,
        mix.sold_qty_milli / 1000,
        mix.sold_value,
    )
}

/// Five orders: one paid (with a line voided before its bill), one voided after payment, one whose
/// bill was voided before payment and billed again, one whose bill was voided before payment and
/// never paid, and one split in two and both parts paid. "Đã gọi" keeps every line; "Đã bán" keeps
/// the lines of the bills that stayed paid, and, with no tax, reduction or fee here, sums to the
/// day's gross.
#[test]
fn sold_counts_the_lines_of_bills_that_stayed_paid() {
    let day = fold(&[
        added(1, 11, PIZZA, 2, 458_000),
        added(1, 12, TEA, 1, 39_000),
        added(1, 13, TEA, 1, 39_000),
        line_voided(1, 13),
        bill(101, 1, &[]),
        settled(101, 497_000),
        added(2, 21, PIZZA, 1, 229_000),
        bill(102, 2, &[21]),
        settled(102, 229_000),
        voided(102),
        added(3, 31, TEA, 2, 78_000),
        bill(103, 3, &[31]),
        voided(103),
        bill(113, 3, &[31]),
        settled(113, 78_000),
        added(4, 41, PIZZA, 1, 229_000),
        bill(104, 4, &[41]),
        voided(104),
        added(5, 51, PIZZA, 1, 229_000),
        added(5, 52, TEA, 1, 39_000),
        bill(105, 5, &[51, 52]),
        bill(115, 5, &[51]),
        bill(125, 5, &[52]),
        event(
            EventType::BillingBillSplit,
            &json!({ "source_bill_id": id(105), "resulting_bill_ids": [id(115), id(125)] }),
        ),
        settled(115, 229_000),
        settled(125, 39_000),
    ]);
    assert_eq!(figures(&day, PIZZA), (5, 1_145_000, 3, 687_000));
    assert_eq!(figures(&day, TEA), (5, 195_000, 4, 156_000));
    let sold: i64 = day.by_item.values().map(|mix| mix.sold_value).sum();
    assert_eq!(sold, day.gross, "the sold column agrees with revenue");
    assert_eq!(day.gross, 843_000);
}

/// A merged bill sells the lines of every bill merged into it, from either order.
#[test]
fn a_merged_bill_sells_every_bill_merged_into_it() {
    let day = fold(&[
        added(1, 11, PIZZA, 1, 229_000),
        added(2, 21, TEA, 1, 39_000),
        bill(101, 1, &[11]),
        bill(102, 2, &[21]),
        event(
            EventType::BillingBillMerged,
            &json!({ "target_bill_id": id(101), "merged_bill_ids": [id(102)] }),
        ),
        settled(101, 268_000),
    ]);
    assert_eq!(figures(&day, PIZZA), (1, 229_000, 1, 229_000));
    assert_eq!(figures(&day, TEA), (1, 39_000, 1, 39_000));
}

/// A line whose price was overridden sells at the new total, as its bill charged it, while "Đã gọi"
/// keeps it as ordered.
#[test]
fn a_repriced_line_sells_at_its_new_total() {
    let day = fold(&[
        added(1, 11, PIZZA, 1, 229_000),
        event(
            EventType::SalesOrderLineRepriced,
            &json!({ "order_id": id(1), "order_line_id": id(11), "unit_price": money(200_000),
                     "previous_unit_price": money(229_000), "line_total": money(200_000),
                     "reason_code_id": id(78) }),
        ),
        bill(101, 1, &[11]),
        settled(101, 200_000),
    ]);
    assert_eq!(figures(&day, PIZZA), (1, 229_000, 1, 200_000));
}

/// A line taken off before it was sent (ADR-0263) was never ordered from the kitchen: it leaves
/// the ordered figures and the bill, while a voided line stays ordered and unsold.
#[test]
fn a_removed_line_is_neither_ordered_nor_sold() {
    let removed = event(
        EventType::SalesOrderLineRemoved,
        &json!({ "order_id": id(1), "order_line_id": id(12) }),
    );
    let day = fold(&[
        added(1, 11, PIZZA, 1, 229_000),
        added(1, 12, TEA, 1, 39_000),
        removed,
        added(1, 13, TEA, 1, 39_000),
        line_voided(1, 13),
        bill(101, 1, &[]),
        settled(101, 229_000),
    ]);
    assert_eq!(figures(&day, PIZZA), (1, 229_000, 1, 229_000));
    assert_eq!(
        figures(&day, TEA),
        (1, 39_000, 0, 0),
        "only the voided tea stays ordered"
    );
}
