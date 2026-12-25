// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Each QR table's shared counters, `qr_table_counts` (migration 0129,
//! [ADR-0317](../../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
//! decision 6).

use super::{block_on, prepared};
use store_postgres::{TableCountKey, TableCountRow};

const TENANT: &str = "tenant-qr-table-counts";

fn key(budget: &str) -> TableCountKey<'_> {
    TableCountKey {
        tenant_id: TENANT,
        store_id: "01STORE000000000000000TC01",
        table_id: "01TABLE000000000000000TC01",
        budget,
    }
}

/// The same window adds, an earlier one (a clock behind) adds to the current one, the next window
/// moves the count to the previous, a later one or another length starts over, and each budget
/// counts apart.
#[test]
fn a_counter_rolls_its_window_as_the_estimate_reads_it() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        admin
            .execute(
                "DELETE FROM qr_table_counts WHERE tenant_id = $1",
                &[&TENANT],
            )
            .await
            .expect("clean");
        let guest = store.qr_guest();
        let orders = key("orders");
        let row = |current_start_ms, current_count, previous_count| TableCountRow {
            window_ms: 60_000,
            current_start_ms,
            current_count,
            previous_count,
        };
        for now in [60_500, 61_000, 59_000] {
            guest
                .add_table_count(&orders, now, 60_000)
                .await
                .expect("add");
        }
        assert_eq!(
            guest.table_count(&orders).await.expect("read"),
            Some(row(60_000, 3, 0))
        );
        guest
            .add_table_count(&orders, 125_000, 60_000)
            .await
            .expect("add");
        assert_eq!(
            guest.table_count(&orders).await.expect("read"),
            Some(row(120_000, 1, 3))
        );
        guest
            .add_table_count(&orders, 400_000, 60_000)
            .await
            .expect("add");
        assert_eq!(
            guest.table_count(&orders).await.expect("read"),
            Some(row(360_000, 1, 0))
        );
        guest
            .add_table_count(&orders, 400_000, 30_000)
            .await
            .expect("add");
        let other_length = guest
            .table_count(&orders)
            .await
            .expect("read")
            .expect("a row");
        assert_eq!(
            (other_length.window_ms, other_length.current_count),
            (30_000, 1)
        );
        assert_eq!(guest.table_count(&key("reads")).await.expect("read"), None);
    });
}
