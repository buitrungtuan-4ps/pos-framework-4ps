// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use std::collections::BTreeSet;
use std::sync::Arc;

use pos_contract_tests::fixtures;
use pos_proto::chain::{ChainHash, ChainLink};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{InventoryItemRestored, InventoryItemSoldOut, SalesOrderGuestsCounted};
use pos_proto::ids::{MenuItemId, OrderId, StoreId, TenantId};
use pos_proto::ulid::Ulid;

use super::{MarkOrder, MemorySoldOut, SoldOutObserver, SoldOutStore, marks_in, newer_than};
use crate::cloud::IngestObserver;

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(7))
}

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(1))
}

fn item(n: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(100 + n))
}

/// A sold-out (`true`) or restore mark for `item(n)`, at seed `seed` and log position `seq`.
fn mark(seed: u32, n: u128, sold_out: bool, seq: Option<u64>) -> EventEnvelope<RawPayload> {
    let mut event = if sold_out {
        fixtures::envelope(
            store(),
            seed,
            &InventoryItemSoldOut {
                menu_item_id: item(n),
                automatic: false,
            },
        )
    } else {
        fixtures::envelope(
            store(),
            seed,
            &InventoryItemRestored {
                menu_item_id: item(n),
            },
        )
    };
    event.chain = seq.map(|seq| ChainLink {
        seq,
        prev_hash: ChainHash::from_hex("00"),
    });
    event
}

async fn held(ledger: &MemorySoldOut) -> BTreeSet<MenuItemId> {
    ledger.sold_out(tenant(), store()).await.expect("read")
}

#[test]
fn only_the_two_marks_are_read_from_a_batch() {
    let other = fixtures::envelope(
        store(),
        9,
        &SalesOrderGuestsCounted {
            order_id: OrderId::new(Ulid::from_u128(5)),
            guest_count: 2,
        },
    );
    let marks = marks_in(&[mark(1, 1, true, None), other, mark(2, 1, false, None)]);
    assert_eq!(
        marks.iter().map(|m| m.sold_out).collect::<Vec<_>>(),
        [true, false]
    );
    assert_eq!(marks[0].menu_item_id, item(1));
}

#[test]
fn the_log_position_orders_marks_before_the_clock_does() {
    let order = |seq, time, id: &str| MarkOrder {
        chain_seq: seq,
        event_time_ms: time,
        event_id: id.to_owned(),
    };
    // A later position wins even with an earlier clock (a till whose clock runs behind).
    assert!(newer_than(
        &order(Some(5), 10, "a"),
        &order(Some(4), 99, "z")
    ));
    assert!(!newer_than(
        &order(Some(4), 99, "z"),
        &order(Some(5), 10, "a")
    ));
    // Without both positions, the time, then the id.
    assert!(newer_than(&order(None, 11, "a"), &order(Some(4), 10, "z")));
    assert!(newer_than(&order(None, 10, "b"), &order(None, 10, "a")));
    assert!(!newer_than(&order(None, 10, "a"), &order(None, 10, "a")));
}

#[tokio::test]
async fn the_observer_keeps_the_newest_mark_and_a_replay_undoes_nothing() {
    let ledger = Arc::new(MemorySoldOut::new());
    let observer = SoldOutObserver::new(Arc::clone(&ledger));
    let batch = [
        mark(1, 1, true, Some(10)),
        mark(2, 2, true, Some(11)),
        mark(3, 2, false, Some(12)),
    ];
    observer.observe(&batch).await;
    assert_eq!(held(&ledger).await, BTreeSet::from([item(1)]));
    // The first batch again, and an older restore of item 1, change nothing.
    observer.observe(&batch[..1]).await;
    observer.observe(&[mark(4, 1, false, Some(9))]).await;
    assert_eq!(held(&ledger).await, BTreeSet::from([item(1)]));
    // A newer restore brings it back.
    observer.observe(&[mark(5, 1, false, Some(13))]).await;
    assert!(held(&ledger).await.is_empty());
}

#[tokio::test]
async fn another_store_reads_none_of_these_marks() {
    let ledger = Arc::new(MemorySoldOut::new());
    SoldOutObserver::new(Arc::clone(&ledger))
        .observe(&[mark(1, 1, true, None)])
        .await;
    let other = StoreId::new(Ulid::from_u128(8));
    assert!(
        ledger
            .sold_out(tenant(), other)
            .await
            .expect("read")
            .is_empty()
    );
}
