// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What each store's till has sold out, `qr_sold_out` (migration 0124,
//! [ADR-0316](../../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)).

use super::{block_on, prepared};
use store_postgres::SoldOutMarkRow;

const TENANT: &str = "tenant-qr-sold-out";
const STORE: &str = "01STORE000000000000000SO01";

fn mark(item: &str, sold_out: bool, seq: Option<i64>, time: i64, id: &str) -> SoldOutMarkRow {
    SoldOutMarkRow {
        tenant_id: TENANT.to_owned(),
        store_id: STORE.to_owned(),
        menu_item_id: item.to_owned(),
        sold_out,
        chain_seq: seq,
        event_time_ms: time,
        event_id: id.to_owned(),
    }
}

/// The newest mark wins by log position, then time, then id; an older one, or the same one again,
/// changes nothing; another tenant reads none of it.
#[test]
fn the_newest_mark_wins_and_a_replay_changes_nothing() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        admin
            .execute("DELETE FROM qr_sold_out WHERE tenant_id = $1", &[&TENANT])
            .await
            .expect("clean");
        let guest = store.qr_guest();
        let read = || async { guest.sold_out_items(TENANT, STORE).await.expect("read") };
        guest
            .record_sold_out(&[
                mark("ITEM1", true, Some(10), 1_000, "A"),
                mark("ITEM2", true, Some(11), 1_001, "B"),
                mark("ITEM2", false, Some(12), 1_002, "C"),
            ])
            .await
            .expect("record");
        assert_eq!(read().await, ["ITEM1"]);
        // An older restore (a lower position, a later clock) and a replay change nothing.
        guest
            .record_sold_out(&[
                mark("ITEM1", false, Some(9), 9_999, "Z"),
                mark("ITEM1", true, Some(10), 1_000, "A"),
            ])
            .await
            .expect("record");
        assert_eq!(read().await, ["ITEM1"]);
        // Without a position on both, time then id decide.
        guest
            .record_sold_out(&[mark("ITEM1", false, None, 2_000, "D")])
            .await
            .expect("record");
        assert!(read().await.is_empty());
        assert!(
            guest
                .sold_out_items("another-tenant", STORE)
                .await
                .expect("read")
                .is_empty()
        );
    });
}
