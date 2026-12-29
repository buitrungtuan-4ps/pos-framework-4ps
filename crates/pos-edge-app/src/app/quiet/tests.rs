// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! When an update may take the store's server down: between guests, or as the business day turns, and
//! never while a card is being taken.

use pos_core::business_date::CutoffHour;
use pos_fakes::FakeStore;
use pos_proto::ClockSource as _;
use pos_proto::ids::{PaymentId, TableId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

use crate::app::tests::{a_counter_order, a_line, actor, cash, edge};
use crate::app::{Edge, EdgeSession};
use crate::clock::SystemClock;

const HOUR_MS: i64 = 3_600_000;

fn now() -> Timestamp {
    SystemClock.now()
}

fn later(minutes: i64) -> Timestamp {
    let at = now().as_milliseconds_since_epoch() + minutes * 60_000;
    Timestamp::from_milliseconds_since_epoch(at).expect("an instant")
}

/// The hour of the day it is `hours` from now, in UTC, which the test's store keeps.
fn hour_in(hours: i64) -> CutoffHour {
    let hour = (now().as_milliseconds_since_epoch() / HOUR_MS + hours).rem_euclid(24);
    CutoffHour::new(u8::try_from(hour).expect("an hour")).expect("an hour of the day")
}

/// A store whose business day turns `hours` from now.
fn day_turns_in(hours: i64) -> Edge<FakeStore> {
    let edge = edge();
    edge.apply_session(EdgeSession {
        cutoff: hour_in(hours),
        ..EdgeSession::bootstrap()
    });
    edge
}

#[test]
fn a_store_is_quiet_once_its_guests_have_paid_and_gone() {
    pos_fakes::executor::run_ready(async {
        let edge = day_turns_in(12);
        assert!(edge.is_quiet(now()), "nobody has come yet");

        let table = TableId::new(Ulid::from_u128(400));
        edge.seat_table(actor(), table, None).await.expect("seats");
        assert!(
            !edge.is_quiet(later(120)),
            "a table with nothing ordered yet"
        );
        edge.add_line(actor(), table, a_line()).await.expect("adds");
        let bill = edge.open_bill(actor(), table).await.expect("bills");
        assert!(!edge.is_quiet(later(120)), "a table that has asked to pay");

        edge.settle_bill(actor(), bill.bill_id, vec![cash(165_000)], None)
            .await
            .expect("settles");
        assert!(
            !edge.is_quiet(later(1)),
            "the next guest may be in the queue"
        );
        assert!(edge.is_quiet(later(20)));
    });
}

#[test]
fn a_counter_order_left_open_holds_an_update_for_a_day_and_no_longer() {
    pos_fakes::executor::run_ready(async {
        let edge = day_turns_in(12);
        a_counter_order(&edge).await;
        assert!(!edge.is_quiet(later(5 * 60)));
        assert!(edge.is_quiet(later(25 * 60 + 5 * 60)));
    });
}

#[test]
fn an_update_waits_no_longer_than_the_turn_of_the_day_but_for_a_card() {
    pos_fakes::executor::run_ready(async {
        let edge = day_turns_in(-1);
        a_counter_order(&edge).await;
        assert!(
            edge.is_quiet(now()),
            "the day turned less than two hours ago"
        );
        assert!(!edge.is_quiet(later(3 * 60)));

        let card = PaymentId::new(Ulid::from_u128(1));
        edge.lock_projection().asked_cards.insert(card, None);
        assert!(!edge.is_quiet(now()), "the terminal is being asked");
    });
}
