// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The materialised rollup as rows
//! ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)):
//! a [`RollupHead`] per store, a [`DayRow`] per business date, and a [`BillRow`] per settled bill or
//! an order's lines per order.
//!
//! [`StoredRollups`] stays the shape the folds work on. [`RollupRows::from_stored`] splits one into
//! rows and [`RollupRows::into_stored`] puts rows back into one, so a pass composes the rows it
//! loaded, folds into them with the unchanged folds, splits the result and writes what changed
//! ([`Changes`]). Splitting what composing gave returns the same rows, which is what makes "only the
//! rows that changed" exact.

pub mod counted;
pub mod keys;
pub mod pass;
pub mod store;

use std::collections::{BTreeMap, BTreeSet};

use pos_proto::ids::EventId;
use serde::{Deserialize, Serialize};

use super::channels::{AppPayment, KeptChannels, LineKey, SettledLine};
use super::floats::KeptFloats;
use super::handovers::KeptHandovers;
use super::held_voids::HeldVoids;
use super::mix::{KeptLine, KeptLines};
use super::projection::StoredRollups;
use super::sold::{KeptSold, OpenBill, SoldItem};
use super::vendors::{KeptVendors, SettledPart, VendorDay};
use super::voids::{KeptBill, KeptBills};
use crate::types::{AdmittedDevice, DailyCash, DailyRevenue, DailyRollup};

/// What the folds carry between events that is not a day's figures or a settled bill: the store's
/// devices, its open shifts, drawers and bills, and what waits for a settle. Each map is bounded by
/// what is open, or by the cap its fold already applies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollupHead {
    /// [`StoredRollups::devices`].
    #[serde(default)]
    pub devices: BTreeMap<String, AdmittedDevice>,
    /// [`StoredRollups::floats`].
    #[serde(default)]
    pub floats: KeptFloats,
    /// [`StoredRollups::handovers`].
    #[serde(default)]
    pub handovers: KeptHandovers,
    /// [`KeptBills::pending_cash`].
    #[serde(default)]
    pub pending_cash: BTreeMap<String, i64>,
    /// [`KeptBills::pending_tenders`].
    #[serde(default)]
    pub pending_tenders: BTreeMap<String, Vec<(String, String, i64)>>,
    /// [`KeptBills::shift_drawers`].
    #[serde(default)]
    pub shift_drawers: BTreeMap<String, String>,
    /// [`KeptSold::bills`].
    #[serde(default)]
    pub open_bills: BTreeMap<String, OpenBill>,
    /// [`KeptChannels::orders`].
    #[serde(default)]
    pub channel_orders: BTreeMap<String, LineKey>,
    /// [`KeptChannels::bills`].
    #[serde(default)]
    pub channel_bills: BTreeMap<String, String>,
    /// [`KeptChannels::pending`].
    #[serde(default)]
    pub channel_pending: BTreeMap<String, Vec<AppPayment>>,
    /// [`KeptVendors::orders`].
    #[serde(default)]
    pub vendor_orders: BTreeMap<String, String>,
    /// [`KeptVendors::bills`].
    #[serde(default)]
    pub vendor_bills: BTreeMap<String, String>,
    /// [`StoredRollups::held_voids`].
    #[serde(default)]
    pub held_voids: HeldVoids,
    /// [`StoredRollups::highest_event_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highest_event_id: Option<EventId>,
}

/// One business date's figures, each report's where it has any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayRow {
    /// [`StoredRollups::days`].
    pub activity: Option<DailyRollup>,
    /// [`StoredRollups::revenue`].
    pub revenue: Option<DailyRevenue>,
    /// [`StoredRollups::cash`].
    pub cash: Option<DailyCash>,
    /// [`KeptVendors::days`].
    pub vendors: Option<BTreeMap<String, VendorDay>>,
}

impl DayRow {
    fn is_empty(&self) -> bool {
        self.activity.is_none()
            && self.revenue.is_none()
            && self.cash.is_none()
            && self.vendors.is_none()
    }
}

/// What a settled bill's void takes back, each fold's part where it kept one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillRow {
    /// The day [`KeptBills::days`] keeps it under, with what it took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub void: Option<(String, KeptBill)>,
    /// [`KeptSold::settled`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sold: Option<(String, Vec<SoldItem>)>,
    /// [`KeptChannels::settled`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<SettledLine>,
    /// [`KeptVendors::settled`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<SettledPart>,
}

impl BillRow {
    fn is_empty(&self) -> bool {
        self.void.is_none()
            && self.sold.is_none()
            && self.channel.is_none()
            && self.vendor.is_none()
    }

    /// The newest day any part was counted on: the date retention keeps it by.
    #[must_use]
    pub fn business_date(&self) -> Option<&str> {
        [
            self.void.as_ref().map(|(day, _)| day.as_str()),
            self.sold.as_ref().map(|(day, _)| day.as_str()),
            self.channel.as_ref().map(|line| line.day.as_str()),
            self.vendor.as_ref().map(|part| part.day.as_str()),
        ]
        .into_iter()
        .flatten()
        .max()
    }
}

/// An order's lines, by line id.
pub type OrderRow = BTreeMap<String, KeptLine>;

/// The newest day an order's lines were added on: the date retention keeps it by.
#[must_use]
pub fn order_business_date(order: &OrderRow) -> Option<&str> {
    order.values().map(|line| line.business_date.as_str()).max()
}

/// A store's rollup as rows: all of them, or the slice one pass loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RollupRows {
    /// The head.
    pub head: RollupHead,
    /// Day rows by `YYYY-MM-DD`.
    pub days: BTreeMap<String, DayRow>,
    /// Kept bills by bill id.
    pub bills: BTreeMap<String, BillRow>,
    /// Kept orders by order id.
    pub orders: BTreeMap<String, OrderRow>,
}

impl RollupRows {
    /// Splits a rollup into rows; its cursor is left to the caller.
    #[must_use]
    pub fn from_stored(stored: StoredRollups) -> Self {
        let mut rows = Self {
            head: RollupHead {
                devices: stored.devices,
                floats: stored.floats,
                handovers: stored.handovers,
                pending_cash: stored.voids.pending_cash,
                pending_tenders: stored.voids.pending_tenders,
                shift_drawers: stored.voids.shift_drawers,
                open_bills: stored.sold.bills,
                channel_orders: stored.channels.orders,
                channel_bills: stored.channels.bills,
                channel_pending: stored.channels.pending,
                vendor_orders: stored.vendors.orders,
                vendor_bills: stored.vendors.bills,
                held_voids: stored.held_voids,
                highest_event_id: stored.highest_event_id,
            },
            days: BTreeMap::new(),
            bills: BTreeMap::new(),
            orders: stored.lines.orders,
        };
        for (date, activity) in stored.days {
            rows.day(date).activity = Some(activity);
        }
        for (date, revenue) in stored.revenue {
            rows.day(date).revenue = Some(revenue);
        }
        for (date, cash) in stored.cash {
            rows.day(date).cash = Some(cash);
        }
        for (date, vendors) in stored.vendors.days {
            rows.day(date).vendors = Some(vendors);
        }
        for (date, bills) in stored.voids.days {
            for (bill_id, bill) in bills {
                rows.bill(bill_id).void = Some((date.clone(), bill));
            }
        }
        for (bill_id, sold) in stored.sold.settled {
            rows.bill(bill_id).sold = Some(sold);
        }
        for (bill_id, line) in stored.channels.settled {
            rows.bill(bill_id).channel = Some(line);
        }
        for (bill_id, part) in stored.vendors.settled {
            rows.bill(bill_id).vendor = Some(part);
        }
        rows
    }

    /// Puts rows back into the rollup the folds work on, with no cursor.
    #[must_use]
    pub fn into_stored(self) -> StoredRollups {
        let head = self.head;
        let mut stored = StoredRollups {
            devices: head.devices,
            floats: head.floats,
            handovers: head.handovers,
            voids: KeptBills {
                pending_cash: head.pending_cash,
                pending_tenders: head.pending_tenders,
                shift_drawers: head.shift_drawers,
                ..KeptBills::default()
            },
            lines: KeptLines {
                orders: self.orders,
            },
            sold: KeptSold {
                bills: head.open_bills,
                settled: BTreeMap::new(),
            },
            channels: KeptChannels {
                orders: head.channel_orders,
                bills: head.channel_bills,
                pending: head.channel_pending,
                settled: BTreeMap::new(),
            },
            vendors: KeptVendors {
                orders: head.vendor_orders,
                bills: head.vendor_bills,
                ..KeptVendors::default()
            },
            held_voids: head.held_voids,
            highest_event_id: head.highest_event_id,
            ..StoredRollups::default()
        };
        for (date, day) in self.days {
            put(&mut stored.days, &date, day.activity);
            put(&mut stored.revenue, &date, day.revenue);
            put(&mut stored.cash, &date, day.cash);
            put(&mut stored.vendors.days, &date, day.vendors);
        }
        for (bill_id, bill) in self.bills {
            if let Some((date, kept)) = bill.void {
                stored
                    .voids
                    .days
                    .entry(date)
                    .or_default()
                    .insert(bill_id.clone(), kept);
            }
            put(&mut stored.sold.settled, &bill_id, bill.sold);
            put(&mut stored.channels.settled, &bill_id, bill.channel);
            put(&mut stored.vendors.settled, &bill_id, bill.vendor);
        }
        stored
    }

    fn day(&mut self, date: String) -> &mut DayRow {
        self.days.entry(date).or_default()
    }

    fn bill(&mut self, bill_id: String) -> &mut BillRow {
        self.bills.entry(bill_id).or_default()
    }

    /// Drops the rows that hold nothing, which splitting never makes: a loaded row a store wrote
    /// empty would otherwise read as changed on every pass.
    pub fn drop_empty(&mut self) {
        self.days.retain(|_, day| !day.is_empty());
        self.bills.retain(|_, bill| !bill.is_empty());
    }
}

fn put<V>(map: &mut BTreeMap<String, V>, key: &str, value: Option<V>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value);
    }
}

/// How one kind of row changed in a pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes<T> {
    /// Rows the pass created.
    pub inserted: BTreeMap<String, T>,
    /// Rows the pass loaded and changed.
    pub updated: BTreeMap<String, T>,
    /// Rows the pass loaded and let go.
    pub deleted: BTreeSet<String>,
}

impl<T> Default for Changes<T> {
    fn default() -> Self {
        Self {
            inserted: BTreeMap::new(),
            updated: BTreeMap::new(),
            deleted: BTreeSet::new(),
        }
    }
}

impl<T: Clone + PartialEq> Changes<T> {
    /// What turned `before` into `after`.
    #[must_use]
    pub fn between(before: &BTreeMap<String, T>, after: &BTreeMap<String, T>) -> Self {
        let mut changes = Self::default();
        for (key, row) in after {
            match before.get(key) {
                None => {
                    changes.inserted.insert(key.clone(), row.clone());
                }
                Some(old) if old != row => {
                    changes.updated.insert(key.clone(), row.clone());
                }
                Some(_) => {}
            }
        }
        for key in before.keys() {
            if !after.contains_key(key) {
                changes.deleted.insert(key.clone());
            }
        }
        changes
    }

    /// Applies these changes to `rows`.
    pub fn apply_to(&self, rows: &mut BTreeMap<String, T>) {
        for key in &self.deleted {
            rows.remove(key);
        }
        for (key, row) in self.inserted.iter().chain(&self.updated) {
            rows.insert(key.clone(), row.clone());
        }
    }

    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inserted.is_empty() && self.updated.is_empty() && self.deleted.is_empty()
    }
}

#[cfg(test)]
pub(crate) mod tests;
