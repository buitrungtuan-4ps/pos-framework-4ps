// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Whether the store can lose its server for a few seconds: what an update waits for before it
//! installs and restarts.
//!
//! Bills survive a restart, but every till loses the server for its length, and the guest notes of the
//! open orders are only in memory (ADR-0157). So an update waits for a gap in trade, and no longer than
//! the start of the next business day, the hour the store itself says its day turns.

use pos_core::business_date::derive_business_date;
use pos_proto::TableState;
use pos_proto::ids::OrderId;
use pos_proto::time::Timestamp;

use crate::app::{Edge, EdgeSession, MILLISECONDS_PER_DAY, Projection};

const MINUTE_MS: i64 = 60_000;

/// How long after the last order, line or payment the store counts as between guests. A counter with
/// a queue has no open order for a moment after each one it is paid for.
const LULL_MS: i64 = 15 * MINUTE_MS;

/// How long after the business day turns an update no longer waits for a gap.
const DAY_TURN_MS: i64 = 120 * MINUTE_MS;

impl<S> Edge<S> {
    /// Whether nobody is being served at `now`, or the business day has just turned.
    #[must_use]
    pub fn is_quiet(&self, now: Timestamp) -> bool {
        day_just_turned(&self.session(), now) || self.held().between_guests(now)
    }

    /// Whether a card terminal is being asked now: its answer would be lost with the process.
    #[must_use]
    pub fn takes_a_card(&self) -> bool {
        !self.held().asked_cards.is_empty()
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Projection> {
        self.projection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Whether the store's business day began within the last [`DAY_TURN_MS`].
fn day_just_turned(session: &EdgeSession, now: Timestamp) -> bool {
    let date = |at| derive_business_date(at, &session.timezone, session.cutoff).ok();
    Timestamp::from_milliseconds_since_epoch(now.as_milliseconds_since_epoch() - DAY_TURN_MS)
        .ok()
        .and_then(date)
        .zip(date(now))
        .is_some_and(|(before, today)| before != today)
}

impl Projection {
    /// Whether nobody is being served: nothing sold or paid in the last [`LULL_MS`], and no order
    /// open. An order nobody has touched for a day is one left open, and does not count.
    fn between_guests(&self, now: Timestamp) -> bool {
        let now = now.as_milliseconds_since_epoch();
        let since = |at: i64| now.saturating_sub(at);
        let seated = self
            .tables
            .iter()
            .filter(|(_, state)| {
                matches!(state, TableState::Occupied | TableState::AwaitingPayment)
            })
            .filter_map(|(table_id, _)| self.table_orders.get(table_id));
        let last_sale = self.orders.keys().map(|order_id| self.touched(*order_id));
        let last_payment = self
            .settled
            .values()
            .map(|receipt| receipt.settle_time.as_milliseconds_since_epoch());
        self.live
            .iter()
            .chain(seated)
            .all(|order_id| since(self.touched(*order_id)) >= MILLISECONDS_PER_DAY)
            && last_sale
                .chain(last_payment)
                .max()
                .is_none_or(|last| since(last) >= LULL_MS)
    }

    /// When `order_id` opened or took its newest line, in Unix milliseconds, read from the ids.
    fn touched(&self, order_id: OrderId) -> i64 {
        let newest_line = self
            .line_ids_for_order(order_id)
            .last()
            .map(|line_id| line_id.as_ulid().timestamp_ms());
        let opened = order_id.as_ulid().timestamp_ms();
        i64::try_from(newest_line.map_or(opened, |line| line.max(opened))).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
mod tests;
