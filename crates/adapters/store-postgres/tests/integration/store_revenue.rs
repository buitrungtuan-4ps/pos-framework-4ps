// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What each store took over a window, read once for the whole tenant.

use pos_proto::{TenantId, Ulid};

use super::{TENANT_B, block_on, prepared};

#[test]
fn stores_are_compared_over_the_window_and_never_across_currencies() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let tenant = TenantId::new(Ulid::from_u128(0x5E11));
        admin
            .batch_execute(&format!(
                "INSERT INTO stores (store_id, tenant_id, name, status) VALUES \
                     ('a', '{tenant}', 'A', 'active'), ('b', '{tenant}', 'B', 'active'), \
                     ('quiet', '{tenant}', 'Quiet', 'active'), ('gone', '{tenant}', 'Gone', 'archived'), \
                     ('other', '{TENANT_B}', 'Other', 'active'); \
                 INSERT INTO rollup_days (tenant_id, store_id, business_date, revenue) \
                 SELECT '{tenant}', of.id, day::date, jsonb_build_object( \
                     'currency_code', CASE WHEN of.id = 'b' AND day = '2026-12-01' THEN 'JPY' ELSE 'VND' END, \
                     'bills', 2, 'net', of.net, 'by_item', '{{}}'::jsonb) \
                 FROM (VALUES ('a', 10), ('b', 100), ('gone', 1000)) AS of(id, net), \
                      generate_series('2026-12-01'::timestamp, '2026-12-04', '1 day') AS day; \
                 INSERT INTO rollup_days (tenant_id, store_id, business_date, activity) \
                 VALUES ('{tenant}', 'quiet', '2026-12-01', '{{}}'); \
                 INSERT INTO rollup_days (tenant_id, store_id, business_date, revenue) \
                 VALUES ('{TENANT_B}', 'other', '2026-12-01', '{{\"currency_code\":\"VND\",\"bills\":1,\"net\":9}}')"
            ))
            .await
            .expect("seed the days");
        let rollups = store.rollups();
        let read = |window, page| {
            let rollups = rollups.clone();
            async move {
                let (rows, total) = rollups
                    .revenue_by_store(tenant, window, page)
                    .await
                    .expect("compare");
                let said = |row: store_postgres::StoreRevenueRow| {
                    format!(
                        "{} {} {} {}",
                        row.name, row.net, row.currency_code, row.bills
                    )
                };
                (rows.into_iter().map(said).collect::<Vec<_>>(), total)
            }
        };

        let (all, total) = read((None, None, 90), (10, 0)).await;
        assert_eq!(
            all,
            ["B 300 VND 6", "B 100 JPY 2", "A 40 VND 8", "Quiet 0  0"]
        );
        assert_eq!(total, 4);
        let ranged = (Some("2026-12-02"), Some("2026-12-03"), 90);
        assert_eq!(
            read(ranged, (1, 1)).await,
            (vec!["A 20 VND 4".to_owned()], 3)
        );
        assert_eq!(
            read((None, None, 1), (1, 0)).await.0,
            ["B 100 VND 2"],
            "the newest day alone"
        );
        assert_eq!(
            read((None, None, 90), (5, 50)).await,
            (Vec::new(), 4),
            "past the end"
        );
    });
}
