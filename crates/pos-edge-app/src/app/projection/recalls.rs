// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a bumped ticket may still be brought back for, and bringing one back
//! ([ADR-0364](../../../../../docs/adr/0364-a-bumped-ticket-comes-back-for-a-minute.md)).

use std::collections::BTreeSet;

use pos_proto::OrderLineState;
use pos_proto::ids::{OrderId, OrderLineId};
use pos_proto::kitchen::RECALL_SECONDS;
use pos_proto::time::Timestamp;

use crate::app::Projection;

/// The most recent bumps held. A kitchen bumps a few lines a second at its busiest, for five minutes.
pub(in crate::app) const MAX_RECENT_BUMPS: usize = 4_096;

/// How long a store lets a bump be recalled, at one moment.
#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct RecallWindow {
    pub(in crate::app) now: Timestamp,
    pub(in crate::app) seconds: u32,
}

impl RecallWindow {
    /// Whether a bump at `at` can still be recalled. A clock that stepped back since leaves it so.
    fn holds(self, at: Timestamp) -> bool {
        self.seconds > 0 && elapsed_ms(at, self.now) <= i64::from(self.seconds) * 1_000
    }
}

fn elapsed_ms(from: Timestamp, to: Timestamp) -> i64 {
    to.as_milliseconds_since_epoch()
        .saturating_sub(from.as_milliseconds_since_epoch())
}

impl Projection {
    /// Notes a bump as recent, and drops what no store could still recall.
    pub(in crate::app) fn note_recent_bump(&mut self, line_id: OrderLineId, at: Timestamp) {
        self.recent_bumps.push_back((at, line_id));
        let longest = RECALL_SECONDS.end() * 1_000;
        while self.recent_bumps.front().is_some_and(|(oldest, _)| {
            self.recent_bumps.len() > MAX_RECENT_BUMPS || elapsed_ms(*oldest, at) > longest
        }) {
            self.recent_bumps.pop_front();
        }
    }

    /// Whether the kitchen boards would show this order's fired lines: it still owes, or it is paid
    /// and sits at no table (ADR-0161).
    fn on_the_boards(&self, order_id: OrderId) -> bool {
        self.live.contains(&order_id) || self.cooks_after_payment(order_id)
    }

    /// Whether a line's bump can still be recalled: made within the store's time, on a line not
    /// voided since, of an order the boards still show.
    pub(in crate::app) fn recallable(&self, line_id: OrderLineId, window: RecallWindow) -> bool {
        self.bumped_lines
            .get(&line_id)
            .is_some_and(|at| window.holds(*at))
            && self.lines.get(&line_id).is_some_and(|record| {
                record.state == OrderLineState::Fired && self.on_the_boards(record.order_id)
            })
    }

    /// The paid orders the kitchen read keeps because a bump of theirs can still be recalled.
    pub(in crate::app) fn recallable_paid_orders(&self, window: RecallWindow) -> BTreeSet<OrderId> {
        self.recent_bumps
            .iter()
            .rev()
            .take_while(|(at, _)| window.holds(*at))
            .filter(|(_, line_id)| self.recallable(*line_id, window))
            .filter_map(|(_, line_id)| self.lines.get(line_id).map(|record| record.order_id))
            .filter(|order_id| !self.live.contains(order_id))
            .collect()
    }

    /// Whether an order's delivery vendor was told it is ready: its last line was bumped, now or
    /// before a recall (ADR-0364 decision 10).
    pub(in crate::app) fn vendor_heard_ready(&self, order_id: OrderId) -> bool {
        self.told_ready.contains(&order_id)
            || (self.vendor(order_id).is_some() && self.order_made(order_id))
    }

    /// Takes lines out of the bumped set, from a live recall and from the fold on rebuild.
    pub(in crate::app) fn mark_recalled(&mut self, order_line_ids: &[OrderLineId]) {
        let orders: BTreeSet<OrderId> = order_line_ids
            .iter()
            .filter_map(|line_id| self.lines.get(line_id).map(|record| record.order_id))
            .collect();
        for order_id in &orders {
            if self.vendor_heard_ready(*order_id) {
                self.told_ready.insert(*order_id);
            }
        }
        for line_id in order_line_ids {
            self.bumped_lines.remove(line_id);
        }
        // A paid order's food is waited for again (ADR-0161).
        for order_id in orders {
            self.refresh_live(order_id);
        }
    }
}
