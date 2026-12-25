// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use std::sync::Arc;

use pos_proto::ids::{ReasonCodeId, StoreId};
use pos_proto::ulid::Ulid;

use super::{GuestOrderStage, StreamSlots, stage_of};
use crate::guest_progress::Progress;
use crate::relay::{AcceptanceRecord, MoneyPayload, OrderStatus, StoreOutcome};

fn accepted(awaiting: bool) -> OrderStatus {
    OrderStatus::Reported(StoreOutcome::Accepted(AcceptanceRecord {
        order_id: "01J00000000000000000000RD1".to_owned(),
        created: true,
        queue_number: None,
        total: MoneyPayload {
            currency_code: "VND".to_owned(),
            amount_minor: 1,
        },
        repriced: false,
        awaiting_staff_confirmation: awaiting,
    }))
}

#[test]
fn the_stage_follows_the_relay_and_then_the_store() {
    assert_eq!(
        stage_of(&OrderStatus::Pending, None).0,
        GuestOrderStage::Received
    );
    let refused = OrderStatus::Reported(StoreOutcome::Rejected {
        status: "failed_precondition".to_owned(),
        message: "an item is not available".to_owned(),
    });
    assert_eq!(
        stage_of(&refused, None),
        (
            GuestOrderStage::Refused,
            Some("FAILED_PRECONDITION".to_owned())
        )
    );
    assert_eq!(stage_of(&accepted(true), None).0, GuestOrderStage::Received);
    assert_eq!(
        stage_of(&accepted(false), None).0,
        GuestOrderStage::Accepted
    );
    let confirmed = Progress {
        confirmed_ms: Some(1),
        ..Progress::default()
    };
    assert_eq!(
        stage_of(&accepted(true), Some(&confirmed)).0,
        GuestOrderStage::Accepted
    );
    let sent = Progress {
        sent_ms: Some(2),
        ..confirmed.clone()
    };
    assert_eq!(
        stage_of(&accepted(true), Some(&sent)).0,
        GuestOrderStage::SentToKitchen
    );
    let rejected = Progress {
        refused: Some(ReasonCodeId::new(Ulid::from_u128(3))),
        ..Progress::default()
    };
    assert_eq!(
        stage_of(&accepted(true), Some(&rejected)).0,
        GuestOrderStage::Refused
    );
}

#[test]
fn slots_are_bounded_per_store_and_in_all_and_given_back() {
    let slots = Arc::new(StreamSlots::new(3));
    let store = |n| StoreId::new(Ulid::from_u128(n));
    let first = slots.take(store(1), 2);
    let second = slots.take(store(1), 2);
    assert!(first.is_some() && second.is_some());
    assert!(slots.take(store(1), 2).is_none(), "the store's bound");
    let third = slots.take(store(2), 2);
    assert!(third.is_some());
    assert!(slots.take(store(3), 2).is_none(), "the replica's bound");
    drop(first);
    assert_eq!(slots.total(), 2);
    assert!(
        slots.take(store(1), 2).is_some(),
        "a slot given back is taken again"
    );
    assert!(Arc::new(StreamSlots::new(0)).take(store(1), 2).is_none());
}
