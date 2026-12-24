// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A line's new quantity, carried into the product mix.
//!
//! `sales.order_line.added` puts a line's item, quantity and total into its day's mix
//! ([`fold_revenue`](super::rollup::fold_revenue)). `sales.order_line.updated` carries only the
//! line's new quantity and total, not its item, so the rollup keeps, for each open order, what each
//! of its lines last added to the mix, and on an update moves that item's ordered quantity and value
//! by the difference, on the day the line was added. An iced tea added at one and raised to two is
//! two in the mix, at the two-glass total, as it is on the bill. The fold stays one event at a time
//! ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)), so the materialised rollup and
//! a fold of the whole log agree.
//!
//! An order's lines are let go when `sales.order.closed` says no line of it can change again. That
//! event ends only an order that owed nothing (a table released empty, a refused guest order). A
//! settled order is never closed by one, so the kept orders are also capped at
//! [`MAX_WAITING`]: past it the oldest order (smallest ULID) goes first, and a later update to one
//! of its lines changes nothing, as for a line the rollup never saw added. Without the cap the blob
//! kept every line the store ever sold, about 390 bytes a line, and reloaded it every pass.
//!
//! The lines kept here are also what a settled bill sold
//! ([ADR-0261](../../../../docs/adr/0261-reports-group-by-base-kind-and-the-mix-shows-ordered-and-sold.md)
//! decision 3, [`super::sold`]), so each keeps its name, whether it was voided and the total a price
//! override gave it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    SalesOrderClosed, SalesOrderLineAdded, SalesOrderLineRemoved, SalesOrderLineRepriced,
    SalesOrderLineUpdated, SalesOrderLineVoided,
};

use super::vendors::MAX_WAITING;
use crate::types::DailyRevenue;

/// What one line last added to its day's mix.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptLine {
    /// The trading day the line was added on, whose mix it counts in.
    pub business_date: String,
    /// The line's menu item, the mix's key.
    pub menu_item_id: String,
    /// Its quantity, in thousandths of a unit.
    pub qty_milli: i64,
    /// Its line total, minor units.
    pub value: i64,
    /// The item's name on the line, for a sold item on a day it was not ordered on.
    #[serde(default)]
    pub name: String,
    /// Its total after a price override (`sales.order_line.repriced`), which the ordered mix leaves
    /// as ordered and a bill charges; `None` where none moved it since it was added or updated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repriced: Option<i64>,
    /// Whether it was voided, which leaves it on no bill.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voided: bool,
}

impl KeptLine {
    /// What a bill charges for it: its total, or its total after a price override.
    #[must_use]
    pub fn billed(&self) -> i64 {
        self.repriced.unwrap_or(self.value)
    }
}

/// The lines of each open order, keyed by order id and then by line id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptLines {
    /// Each open order's lines.
    #[serde(default)]
    pub orders: BTreeMap<String, BTreeMap<String, KeptLine>>,
}

/// Folds a line's update into its day's mix, and keeps what each line added so an update can.
/// Every other event is ignored, and a payload that fails to decode is skipped, as the other folds
/// skip one. A line the rollup never saw added, one added before the rollup kept lines, changes
/// nothing.
pub fn fold_line_updates(
    kept: &mut KeptLines,
    revenue: &mut BTreeMap<String, DailyRevenue>,
    event: &EventEnvelope<RawPayload>,
) {
    match event.event_type.as_str() {
        "sales.order_line.added" => {
            if let Ok(line) = event.data.decode::<SalesOrderLineAdded>() {
                kept.orders
                    .entry(line.order_id.to_string())
                    .or_default()
                    .insert(
                        line.order_line_id.to_string(),
                        KeptLine {
                            business_date: event.business_date.to_string(),
                            menu_item_id: line.menu_item_id.to_string(),
                            qty_milli: line.quantity.as_milli(),
                            value: line.line_total.amount_minor,
                            name: line.display_name.to_string(),
                            repriced: None,
                            voided: false,
                        },
                    );
                while kept.orders.len() > MAX_WAITING {
                    kept.orders.pop_first();
                }
            }
        }
        "sales.order_line.updated" => {
            if let Ok(update) = event.data.decode::<SalesOrderLineUpdated>()
                && let Some(line) = kept
                    .orders
                    .get_mut(&update.order_id.to_string())
                    .and_then(|lines| lines.get_mut(&update.order_line_id.to_string()))
            {
                let qty_milli = update.quantity.as_milli();
                let value = update.line_total.amount_minor;
                if let Some(mix) = revenue
                    .get_mut(&line.business_date)
                    .and_then(|day| day.by_item.get_mut(&line.menu_item_id))
                {
                    mix.ordered_qty_milli = mix
                        .ordered_qty_milli
                        .saturating_add(qty_milli.saturating_sub(line.qty_milli));
                    mix.ordered_value = mix
                        .ordered_value
                        .saturating_add(value.saturating_sub(line.value));
                }
                line.qty_milli = qty_milli;
                line.value = value;
                line.repriced = None;
            }
        }
        "sales.order_line.repriced" => {
            if let Ok(repriced) = event.data.decode::<SalesOrderLineRepriced>()
                && let Some(line) = kept_line(kept, &repriced.order_id, &repriced.order_line_id)
            {
                line.repriced = Some(repriced.line_total.amount_minor);
            }
        }
        "sales.order_line.voided" => {
            if let Ok(voided) = event.data.decode::<SalesOrderLineVoided>()
                && let Some(line) = kept_line(kept, &voided.order_id, &voided.order_line_id)
            {
                line.voided = true;
            }
        }
        // A line never sent, taken off the order (ADR-0263): nothing was ordered from the kitchen,
        // so it leaves the ordered figures and is no longer kept. A void stays ordered.
        "sales.order_line.removed" => {
            if let Ok(removed) = event.data.decode::<SalesOrderLineRemoved>()
                && let Some(line) = kept
                    .orders
                    .get_mut(&removed.order_id.to_string())
                    .and_then(|lines| lines.remove(&removed.order_line_id.to_string()))
                && let Some(mix) = revenue
                    .get_mut(&line.business_date)
                    .and_then(|day| day.by_item.get_mut(&line.menu_item_id))
            {
                mix.ordered_qty_milli = mix.ordered_qty_milli.saturating_sub(line.qty_milli);
                mix.ordered_value = mix.ordered_value.saturating_sub(line.value);
            }
        }
        "sales.order.closed" => {
            if let Ok(closed) = event.data.decode::<SalesOrderClosed>() {
                kept.orders.remove(&closed.order_id.to_string());
            }
        }
        _ => {}
    }
}

/// The kept line `line_id` of `order_id`, where the rollup saw it added.
fn kept_line<'a>(
    kept: &'a mut KeptLines,
    order_id: &impl ToString,
    line_id: &impl ToString,
) -> Option<&'a mut KeptLine> {
    kept.orders
        .get_mut(&order_id.to_string())
        .and_then(|lines| lines.get_mut(&line_id.to_string()))
}

#[cfg(test)]
mod tests;
