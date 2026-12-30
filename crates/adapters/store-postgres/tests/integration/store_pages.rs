// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The stores and the fleet, a page at a time (ADR-0098): each order, the search and the total,
//! against the statements that answer them.

use store_postgres::{FleetOrder, FleetStoreRow, StoreOrder};
use tokio_postgres::Client;

use super::{TENANT_A, TENANT_B, block_on, prepared};

/// Thirty stores of one tenant with what the fleet's orders read, and one of another tenant.
async fn seeded(admin: &Client) {
    admin
        .batch_execute(&format!(
            "INSERT INTO brands (brand_id, tenant_id, name) VALUES ('brand-z', '{TENANT_A}', 'Zeta'); \
             INSERT INTO stores (store_id, tenant_id, brand_id, name, status, created_at) \
             SELECT 'store-' || lpad(n::text, 2, '0'), '{TENANT_A}', \
                    CASE WHEN n % 3 = 0 THEN 'brand-z' END, 'Quán ' || lpad((n * 7 % 30)::text, 2, '0'), \
                    CASE WHEN n % 5 = 0 THEN 'archived' ELSE 'active' END, \
                    timestamptz '2026-01-01' + n * interval '1 hour' FROM generate_series(1, 30) n; \
             INSERT INTO stores (store_id, tenant_id, name) VALUES ('store-other', '{TENANT_B}', 'Quán 01'); \
             INSERT INTO store_liveness (tenant_id, store_id, last_seen_at, outbox_depth, \
                    disk_free_bytes, disk_total_bytes, config_delivery, package_version_id, \
                    package_reported_at, package_refused_config_version_id, device_reads) \
             SELECT '{TENANT_A}', 'store-' || lpad(n::text, 2, '0'), 1000 * n, n, 100 - n, 100, \
                    CASE WHEN n = 4 THEN 'CONFIG_DELIVERY_POLL' ELSE 'CONFIG_DELIVERY_WAKE' END, 'p1', 1, \
                    CASE WHEN n = 9 THEN 'v9' END, \
                    jsonb_build_array(jsonb_build_object('package_version_id', \
                        CASE WHEN n = 8 THEN 'p0' ELSE 'p1' END)) \
             FROM generate_series(1, 20) n"
        ))
        .await
        .expect("seed the stores");
}

#[test]
fn a_page_of_stores_is_a_window_on_every_order() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        seeded(&admin).await;
        let registry = store.registry();

        let whole: Vec<String> = registry
            .fetch_stores(TENANT_A)
            .await
            .expect("every store")
            .into_iter()
            .map(|row| row.store_id)
            .collect();
        for order in [
            StoreOrder::Newest,
            StoreOrder::Name,
            StoreOrder::Brand,
            StoreOrder::Status,
        ] {
            let mut read = [Vec::new(), Vec::new()];
            for (ids, descending) in read.iter_mut().zip([false, true]) {
                for offset in [0, 12, 24] {
                    let (rows, total) = registry
                        .fetch_stores_page(TENANT_A, None, (order, descending), (12, offset))
                        .await
                        .expect("a page");
                    assert_eq!(total, 30);
                    ids.extend(rows.into_iter().map(|row| row.store_id));
                }
            }
            let [forward, mut back] = read;
            back.reverse();
            assert_eq!(
                forward, back,
                "{order:?} reversed is the same order backwards"
            );
            if order == StoreOrder::Newest {
                assert_eq!(forward, whole, "the default order is the whole read's");
            }
        }
    });
}

#[test]
fn a_store_search_counts_what_it_matched_in_its_own_tenant() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        seeded(&admin).await;
        let newest = (StoreOrder::Newest, false);
        let registry = store.registry();
        for (needle, matched) in [("QUÁN 01", 1), ("quán", 30), ("%", 0), ("phở", 0)] {
            let (rows, total) = registry
                .fetch_stores_page(TENANT_A, Some(needle), newest, (5, 0))
                .await
                .expect("a search");
            assert_eq!(
                (i64::try_from(rows.len()).expect("a count"), total),
                (matched.min(5), matched),
                "{needle}"
            );
        }
        let (rows, total) = registry
            .fetch_stores_page(TENANT_A, Some("quán"), newest, (5, 60))
            .await
            .expect("past the end");
        assert_eq!(
            (rows.len(), total),
            (0, 30),
            "an empty page still says how many matched"
        );
    });
}

/// The store at `at` on a page of the fleet.
fn id(rows: &[FleetStoreRow], at: usize) -> Option<&str> {
    rows.get(at).map(|row| row.store_id.as_str())
}

#[test]
fn a_page_of_the_fleet_puts_the_stores_that_need_somebody_first() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        seeded(&admin).await;
        let fleet = store.fleet();
        // Stores 21 to 30 have never reported, so where silence sorts first the lowest of them leads.
        for (order, first) in [
            (FleetOrder::Newest, "store-30"),
            (FleetOrder::Name, "store-30"),
            (FleetOrder::LastSeen, "store-21"),
            (FleetOrder::Config, "store-01"),
            (FleetOrder::Backlog, "store-01"),
            (FleetOrder::Outbox, "store-21"),
            (FleetOrder::Delivery, "store-04"),
            (FleetOrder::Package, "store-09"),
            (FleetOrder::Disk, "store-20"),
            (FleetOrder::Installed, "store-01"),
            (FleetOrder::SelfTest, "store-01"),
            (FleetOrder::Reported, "store-01"),
        ] {
            let (rows, total) = fleet
                .list_page(TENANT_A, None, (order, false), (2, 0))
                .await
                .expect("a page of the fleet");
            assert_eq!((rows.len(), total), (2, 30), "{order:?}");
            assert_eq!(id(&rows, 0), Some(first), "{order:?}");
            if order == FleetOrder::Package {
                assert_eq!(
                    id(&rows, 1),
                    Some("store-08"),
                    "then a store with a till behind"
                );
            }
            let (last, _) = fleet
                .list_page(TENANT_A, None, (order, true), (1, 29))
                .await
                .expect("the last row, reversed");
            assert_eq!(
                id(&last, 0),
                Some(first),
                "{order:?} reversed ends where it began"
            );
        }
        let (rows, total) = fleet
            .list_page(
                TENANT_A,
                Some("quán 07"),
                (FleetOrder::Name, false),
                (12, 0),
            )
            .await
            .expect("a search");
        assert_eq!((rows.len(), total), (1, 1));
        assert_eq!(
            rows.first().and_then(|row| row.last_seen_at_ms),
            Some(1000),
            "a page's row is the list's row"
        );
    });
}
