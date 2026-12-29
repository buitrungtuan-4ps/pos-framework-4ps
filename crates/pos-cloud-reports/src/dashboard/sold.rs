// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a day's bills sold of each item: the product mix's "Đã bán"
//! ([ADR-0261](../../../../docs/adr/0261-reports-group-by-base-kind-and-the-mix-shows-ordered-and-sold.md)
//! decision 3), beside what was ordered.
//!
//! One event at a time ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)): each open
//! bill's lines are kept from its `billing.bill.opened` (a split's parts open with their own, a
//! merge adds the merged bills' to its target); a settle adds each of them, as
//! [`super::mix`] keeps it, to its item on the settle's day, which is the day revenue counts the bill
//! on; and a void after payment takes them back from that day. A bill voided before payment never
//! settles, so its lines sell only if a later bill of them does. A bill that names no lines covers
//! every line of its order not voided, as the edge reads one from before lines were named. Every
//! kept map is bounded.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    BillingBillMerged, BillingBillOpened, BillingBillSettled, BillingBillSplit, BillingBillVoided,
};

use super::mix::KeptLines;
use super::rollup::empty_revenue;
use super::vendors::MAX_WAITING;
use crate::types::DailyRevenue;

/// Lines of one order a bill covers: the order's id, and the lines' (none named: every line of the
/// order not voided).
pub type BillPart = (String, Vec<String>);

/// An open bill: the lines it covers, its own order's first, then those of each bill merged into it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenBill {
    /// Its parts.
    pub parts: Vec<BillPart>,
}

/// What a settled bill sold of one item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoldItem {
    /// The item's `menu_item_id`.
    pub menu_item_id: String,
    /// In thousandths of a unit.
    pub qty_milli: i64,
    /// Minor units.
    pub value: i64,
}

/// The bills a later event still needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptSold {
    /// Each open bill, by bill id.
    #[serde(default)]
    pub bills: BTreeMap<String, OpenBill>,
    /// Each settled bill's day and what it sold, by bill id, until it is voided or ages out.
    #[serde(default)]
    pub settled: BTreeMap<String, (String, Vec<SoldItem>)>,
}

/// Inserts into a kept map, dropping its oldest (smallest ULID) entry past [`MAX_WAITING`].
fn keep<V>(map: &mut BTreeMap<String, V>, key: String, value: V) {
    map.insert(key, value);
    while map.len() > MAX_WAITING {
        map.pop_first();
    }
}

/// Folds one event into the days' sold figures. Every other event is ignored, and a payload that
/// fails to decode is skipped, as the other folds skip one. Run after
/// [`fold_line_updates`](super::mix::fold_line_updates), so a settle reads its lines as they last
/// stood.
pub fn fold_sold(
    kept: &mut KeptSold,
    lines: &KeptLines,
    revenue: &mut BTreeMap<String, DailyRevenue>,
    event: &EventEnvelope<RawPayload>,
) {
    match event.event_type.as_str() {
        "billing.bill.opened" => {
            if let Ok(opened) = event.data.decode::<BillingBillOpened>() {
                let line_ids = opened
                    .order_line_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                let bill = OpenBill {
                    parts: vec![(opened.order_id.to_string(), line_ids)],
                };
                keep(&mut kept.bills, opened.bill_id.to_string(), bill);
            }
        }
        "billing.bill.split" => {
            if let Ok(split) = event.data.decode::<BillingBillSplit>() {
                kept.bills.remove(&split.source_bill_id.to_string());
            }
        }
        "billing.bill.merged" => {
            if let Ok(merged) = event.data.decode::<BillingBillMerged>() {
                let mut absorbed = Vec::new();
                for bill in &merged.merged_bill_ids {
                    if let Some(bill) = kept.bills.remove(&bill.to_string()) {
                        absorbed.extend(bill.parts);
                    }
                }
                if let Some(target) = kept.bills.get_mut(&merged.target_bill_id.to_string()) {
                    target.parts.extend(absorbed);
                }
            }
        }
        "billing.bill.settled" => {
            if let Ok(settled) = event.data.decode::<BillingBillSettled>()
                && let Some(bill) = kept.bills.remove(&settled.bill_id.to_string())
            {
                let day = event.business_date.to_string();
                let (items, names) = sold_items(lines, &bill);
                add(revenue, &day, &items, &names, 1);
                keep(&mut kept.settled, settled.bill_id.to_string(), (day, items));
            }
        }
        "billing.bill.voided" => {
            if let Ok(voided) = event.data.decode::<BillingBillVoided>() {
                void(kept, revenue, &voided.bill_id.to_string());
            }
        }
        _ => {}
    }
}

/// Takes a bill voided after payment back out of its day's sold figures, and forgets one voided before.
pub(super) fn void(
    kept: &mut KeptSold,
    revenue: &mut BTreeMap<String, DailyRevenue>,
    bill_id: &str,
) {
    kept.bills.remove(bill_id);
    if let Some((day, items)) = kept.settled.remove(bill_id) {
        add(revenue, &day, &items, &BTreeMap::new(), -1);
    }
}

/// What `bill`'s lines sell, one entry per line the rollup kept, and each item's name.
fn sold_items<'a>(
    lines: &'a KeptLines,
    bill: &OpenBill,
) -> (Vec<SoldItem>, BTreeMap<&'a str, &'a str>) {
    let mut items = Vec::new();
    let mut names = BTreeMap::new();
    for (order_id, line_ids) in &bill.parts {
        let Some(order) = lines.orders.get(order_id) else {
            continue;
        };
        for (line_id, line) in order {
            let covered = if line_ids.is_empty() {
                !line.voided
            } else {
                line_ids.contains(line_id)
            };
            if covered {
                names.insert(line.menu_item_id.as_str(), line.name.as_str());
                items.push(SoldItem {
                    menu_item_id: line.menu_item_id.clone(),
                    qty_milli: line.qty_milli,
                    value: line.billed(),
                });
            }
        }
    }
    (items, names)
}

/// Adds `items` (`sign` 1) or takes them back (`sign` -1) on `day`; an item left with nothing
/// ordered or sold on the day goes. A new entry takes its name from `names`.
fn add(
    revenue: &mut BTreeMap<String, DailyRevenue>,
    day: &str,
    items: &[SoldItem],
    names: &BTreeMap<&str, &str>,
    sign: i64,
) {
    let revenue_day = revenue
        .entry(day.to_owned())
        .or_insert_with(|| empty_revenue(day));
    for item in items {
        let mix = revenue_day
            .by_item
            .entry(item.menu_item_id.clone())
            .or_default();
        if mix.name.is_empty()
            && let Some(name) = names.get(item.menu_item_id.as_str())
        {
            (*name).clone_into(&mut mix.name);
        }
        mix.sold_qty_milli = mix
            .sold_qty_milli
            .saturating_add(item.qty_milli.saturating_mul(sign));
        mix.sold_value = mix
            .sold_value
            .saturating_add(item.value.saturating_mul(sign));
        let nothing = mix.ordered_qty_milli == 0
            && mix.ordered_value == 0
            && mix.sold_qty_milli == 0
            && mix.sold_value == 0;
        if nothing {
            revenue_day.by_item.remove(&item.menu_item_id);
        }
    }
}

#[cfg(test)]
mod tests;
