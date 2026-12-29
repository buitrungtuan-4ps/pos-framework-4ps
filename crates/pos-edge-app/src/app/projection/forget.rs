// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Dropping from memory the orders that ended days ago, with everything kept for them, so the
//! projection is bounded by a few days of trade and not by how long the edge has been running.
//!
//! Only memory: the event log keeps them for its own retention (ADR-0145). What a till can still do
//! to a paid bill, print its receipt again or void it, ends with its business day or its shift, and
//! two days is past any business day.

use std::collections::HashSet;

use pos_proto::ids::{BillId, OrderId, ShiftId};
use pos_proto::time::Timestamp;
use pos_proto::{BillState, ShiftState};

use crate::app::{MILLISECONDS_PER_DAY, Projection, StaffDecision};

/// How many days an ended order stays in memory.
const ENDED_KEPT_DAYS: i64 = 2;

impl Projection {
    /// Drops every order that ended over [`ENDED_KEPT_DAYS`] before `now`, with its lines, bills,
    /// receipts and invoice references, and every shift closed as long ago; answers how many orders.
    pub(in crate::app) fn forget_ended(&mut self, now: Timestamp) -> usize {
        let cutoff = now
            .as_milliseconds_since_epoch()
            .saturating_sub(ENDED_KEPT_DAYS.saturating_mul(MILLISECONDS_PER_DAY));
        let at_tables: HashSet<OrderId> = self.table_orders.values().copied().collect();
        // An open shift's figures may still give a bill of it back.
        let in_open_shifts: HashSet<BillId> = self
            .shifts
            .values()
            .filter(|shift| shift.state != ShiftState::Closed)
            .flat_map(|shift| shift.bill_channels.keys().chain(shift.bill_tenders.keys()))
            .copied()
            .collect();
        let forgotten: HashSet<OrderId> = self
            .orders
            .keys()
            .chain(self.order_lines.keys())
            .chain(self.order_bill_ids.keys())
            .chain(self.closed_orders.iter())
            .copied()
            .filter(|order_id| {
                !at_tables.contains(order_id)
                    && older(order_id.as_ulid().timestamp_ms(), cutoff)
                    && self.ended_before(*order_id, cutoff, &in_open_shifts)
            })
            .collect();
        for order_id in &forgotten {
            self.forget_order(*order_id);
        }
        self.forget_orphans(cutoff, &in_open_shifts);
        self.forget_shifts(cutoff);
        forgotten.len()
    }

    /// Whether `order_id` has ended, and nothing of it is needed any more or happened since `cutoff`.
    fn ended_before(
        &self,
        order_id: OrderId,
        cutoff: i64,
        in_open_shifts: &HashSet<BillId>,
    ) -> bool {
        let bills = self
            .order_bill_ids
            .get(&order_id)
            .map_or(&[][..], Vec::as_slice);
        let ended = self.closed_orders.contains(&order_id)
            || self.staff_decision(order_id) == Some(StaffDecision::Rejected)
            || self.latest_bill_in(order_id, BillState::Settled).is_some()
            || self.voided_after_payment(order_id);
        ended
            && !self.live.contains(&order_id)
            && self.latest_bill_in(order_id, BillState::Open).is_none()
            && self
                .cooking
                .get(&order_id)
                .is_none_or(|fired| fired.as_milliseconds_since_epoch() < cutoff)
            && bills.iter().all(|bill_id| {
                !in_open_shifts.contains(bill_id)
                    && !self.invoices.still_needs(*bill_id)
                    && self
                        .settled
                        .get(bill_id)
                        .is_none_or(|it| it.settle_time.as_milliseconds_since_epoch() < cutoff)
            })
    }

    /// Drops everything held for `order_id`.
    fn forget_order(&mut self, order_id: OrderId) {
        for line_id in self.order_lines.remove(&order_id).unwrap_or_default() {
            self.lines.remove(&line_id);
            self.bumped_lines.remove(&line_id);
        }
        for bill_id in self.order_bill_ids.remove(&order_id).unwrap_or_default() {
            self.bills.remove(&bill_id);
            self.settled.remove(&bill_id);
            self.paid.remove(&bill_id);
        }
        self.orders.remove(&order_id);
        self.closed_orders.remove(&order_id);
        self.staff_decisions.remove(&order_id);
        self.guest_counts.remove(&order_id);
        self.package_versions.remove(&order_id);
        self.opening_acts.remove(&order_id);
        self.recipients.remove(&order_id);
        self.order_vendors.remove(&order_id);
        self.order_tokens.remove(&order_id);
        self.cooking.remove(&order_id);
        self.told_ready.remove(&order_id);
    }

    /// Drops the receipts, payments and invoice references of bills not held here: the bills just
    /// forgotten, and those whose opening the log no longer has.
    fn forget_orphans(&mut self, cutoff: i64, in_open_shifts: &HashSet<BillId>) {
        let bills = &self.bills;
        self.settled.retain(|bill_id, receipt| {
            bills.contains_key(bill_id)
                || receipt.settle_time.as_milliseconds_since_epoch() >= cutoff
        });
        let settled = &self.settled;
        self.paid.retain(|bill_id, _| {
            bills.contains_key(bill_id)
                || settled.contains_key(bill_id)
                || in_open_shifts.contains(bill_id)
                || !older(bill_id.as_ulid().timestamp_ms(), cutoff)
        });
        self.invoices.forget_issued(|bill_id, issued_ms| {
            bills.contains_key(&bill_id) || !older(issued_ms, cutoff)
        });
    }

    /// Drops the shifts that opened before `cutoff` and are closed, but the one each drawer closed
    /// last and any a kept shift took its drawer over from, whose handover slip prints both.
    fn forget_shifts(&mut self, cutoff: i64) {
        let last_closed: HashSet<ShiftId> = self.last_closed.values().copied().collect();
        let stays: HashSet<ShiftId> = self
            .shifts
            .iter()
            .filter(|(shift_id, shift)| {
                shift.state != ShiftState::Closed
                    || last_closed.contains(shift_id)
                    || shift.opened_time.as_milliseconds_since_epoch() >= cutoff
            })
            .flat_map(|(shift_id, shift)| [Some(*shift_id), shift.handed_over_from])
            .flatten()
            .collect();
        self.shifts.retain(|shift_id, _| stays.contains(shift_id));
    }
}

/// Whether an instant in Unix milliseconds is before `cutoff`.
fn older(instant_ms: u64, cutoff: i64) -> bool {
    i64::try_from(instant_ms).is_ok_and(|instant| instant < cutoff)
}

#[cfg(test)]
mod tests;
