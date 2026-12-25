// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The batch `append` is one statement, and it must keep the per-event loop's semantics for the case
//! the shared contract does not reach: a key repeated *inside* one batch. And it writes no outbox
//! row, which the contract can only see through the port (ADR-0307).

use super::{block_on, prepared};
use pos_contract_tests::fixtures;
use pos_ports::{EventStore, Transactional, TxContext};
use pos_proto::{StoreId, Ulid};

/// A batch carrying one `event_id` twice keeps the first copy and counts the second as a duplicate,
/// and no append writes a row to `event_outbox`.
#[test]
fn a_key_repeated_inside_a_batch_keeps_its_first_copy_and_no_outbox_row_is_written() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let store_id = StoreId::new(Ulid::from_u128(0xBA7C));
        let stored = fixtures::activation(store_id, 1);
        let mut tx = store.begin().await.expect("begin");
        store
            .append(&mut tx, core::slice::from_ref(&stored))
            .await
            .expect("append the stored event");
        tx.commit().await.expect("commit");

        // Seeds 3 and 2 out of order, so batch order and id order disagree; seed 3 twice, the
        // second time with another body; and seed 1, already stored.
        let first_three = fixtures::activation(store_id, 3);
        let batch = [
            first_three.clone(),
            fixtures::activation(store_id, 2),
            fixtures::activation_with_other_body(store_id, 3),
            fixtures::activation_with_other_body(store_id, 1),
        ];
        let mut tx = store.begin().await.expect("begin");
        let outcome = store.append(&mut tx, &batch).await.expect("append");
        tx.commit().await.expect("commit");
        assert_eq!(
            (outcome.appended, outcome.duplicates),
            (2, 2),
            "two new events; the repeat and the stored one are duplicates"
        );

        let stored_three: String = admin
            .query_one(
                "SELECT envelope::text FROM events WHERE event_id = $1",
                &[&first_three.event_id.to_string()],
            )
            .await
            .expect("read the stored copy")
            .get(0);
        assert_eq!(
            stored_three,
            serde_json::to_string(&first_three).expect("encode"),
            "the first copy in the batch is the one stored, byte for byte"
        );

        let outbox_rows: i64 = admin
            .query_one("SELECT count(*) FROM event_outbox", &[])
            .await
            .expect("count the outbox table")
            .get(0);
        assert_eq!(
            outbox_rows, 0,
            "the cloud keeps no outbox: nothing reads it, so nothing is written to it (ADR-0307)"
        );
    });
}
