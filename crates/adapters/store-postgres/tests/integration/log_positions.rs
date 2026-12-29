// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Where an event stands in the cloud's log: the order it arrived in, whatever its id
//! ([ADR-0349](../../../../../docs/adr/0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md)
//! decisions 1 and 2, [ADR-0351](../../../../../docs/adr/0351-every-event-is-chained-and-positioned-from-the-first-one.md)
//! decisions 5 and 6).

use core::time::Duration;

use super::{block_on, prepared};
use pos_contract_tests::fixtures;
use pos_ports::{EventStore, Transactional, TxContext};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::{StoreId, Ulid};
use store_postgres::PostgresStore;
use tokio_postgres::Client;

async fn append(store: &PostgresStore, events: &[EventEnvelope<RawPayload>]) {
    let mut tx = store.begin().await.expect("begin");
    store.append(&mut tx, events).await.expect("append");
    tx.commit().await.expect("commit");
}

/// The store's events as `(event_id, position)`, in the order of their positions.
async fn positions(admin: &Client, store_id: StoreId) -> Vec<(String, i64)> {
    admin
        .query(
            "SELECT event_id, position FROM events WHERE store_id = $1 ORDER BY position, event_id",
            &[&store_id.to_string()],
        )
        .await
        .expect("read the positions")
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

fn ids(events: &[EventEnvelope<RawPayload>]) -> Vec<String> {
    events
        .iter()
        .map(|event| event.event_id.to_string())
        .collect()
}

/// Positions follow the batch and then the next batch, not the ids; an event pushed again keeps its own.
#[test]
fn an_event_stands_where_it_arrived() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0x9051));
        let arrived = [7, 9, 8, 2, 1].map(|seed| fixtures::activation(store_id, seed));
        append(&store, &arrived[..3]).await;
        append(&store, &arrived[3..]).await;

        let stored = positions(&admin, store_id).await;
        let order: Vec<_> = stored.iter().map(|(id, _)| id.clone()).collect();
        assert_eq!(order, ids(&arrived));
        assert!(
            stored.iter().all(|(_, position)| *position > 0),
            "position 0 is a restored row's: {stored:?}"
        );

        append(&store, &arrived).await;
        assert_eq!(positions(&admin, store_id).await, stored);
    });
}

/// A second append to a store waits for the first to commit, so its positions are seen in order. An
/// append to another store does not wait.
#[test]
fn appends_to_one_store_are_taken_one_at_a_time() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let [one, other] = [0x9052, 0x9053].map(|id| StoreId::new(Ulid::from_u128(id)));
        let (first, second) = (fixtures::activation(one, 5), fixtures::activation(one, 3));

        let mut open = store.begin().await.expect("begin");
        store
            .append(&mut open, core::slice::from_ref(&first))
            .await
            .expect("append");

        let waiting = tokio::spawn({
            let (store, second) = (store.clone(), second.clone());
            async move { append(&store, &[second]).await }
        });
        append(&store, &[fixtures::activation(other, 4)]).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            !waiting.is_finished(),
            "the second append waits for the first"
        );

        open.commit().await.expect("commit");
        waiting.await.expect("the second append");
        let order: Vec<_> = positions(&admin, one)
            .await
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(order, ids(&[first, second]));
    });
}

/// A row restored from an archive stands at position 0, and one still there keeps its position.
#[test]
fn a_restored_event_stands_at_position_zero() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0x9054));
        let events = [1, 2].map(|seed| fixtures::activation(store_id, seed));
        append(&store, &events[1..]).await;
        let kept = positions(&admin, store_id).await;

        assert_eq!(store.restore_events(&events).await.expect("restore"), 1);

        let stored = positions(&admin, store_id).await;
        let restored = events.first().expect("two events").event_id.to_string();
        let expected: Vec<_> = [(restored, 0)].into_iter().chain(kept).collect();
        assert_eq!(stored, expected);
    });
}

/// An event that arrives below the store's highest id is counted once, and the store is listed from the
/// time it arrived; one that arrives in order, again, or from an archive is not.
#[test]
fn an_event_that_arrives_late_is_counted_on_its_store() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0x9055));
        let [low, high, higher, archived] =
            [2, 5, 6, 1].map(|seed| fixtures::activation(store_id, seed));
        append(&store, core::slice::from_ref(&high)).await;
        append(&store, &[higher]).await;
        store.restore_events(&[archived]).await.expect("restore");
        assert_eq!(store.late_events_since(0).await.expect("read"), []);

        append(&store, &[low.clone(), high]).await;
        append(&store, &[low]).await;
        let late = store.late_events_since(0).await.expect("read");
        let [row] = late.as_slice() else {
            panic!("one store: {late:?}");
        };
        assert_eq!(
            (row.store_id.as_str(), row.late_events),
            (store_id.to_string().as_str(), 1)
        );
        let after = store.late_events_since(row.last_late_ms + 1).await;
        assert_eq!(after.expect("read"), []);
    });
}
