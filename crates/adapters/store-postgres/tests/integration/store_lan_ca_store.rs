// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN CA's rows (ADR-0281, migration 0112).

use super::{TENANT_A, TENANT_B, block_on, prepared};

use store_postgres::{StoreLanIntermediateRow, StoreLanRootRow};

fn root(byte: u8) -> StoreLanRootRow {
    StoreLanRootRow {
        root_version: 1,
        cert_der: vec![byte; 300],
        keeper_version: 1,
        wrapped_key: vec![byte; 180],
        organisation: "Test deployment".to_owned(),
        created_at_ms: 1_800_000_000_000,
        not_after_ms: 2_115_000_000_000,
    }
}

fn intermediate(tenant_id: &str, store_id: &str, issued_at_ms: i64) -> StoreLanIntermediateRow {
    StoreLanIntermediateRow {
        tenant_id: tenant_id.to_owned(),
        store_id: store_id.to_owned(),
        root_version: 1,
        cert_der: vec![9; 400],
        issued_at_ms,
        not_after_ms: issued_at_ms + 31_536_000_000,
    }
}

/// One root per version, the first writer wins; a store's newest intermediate replaces its older
/// one, each tenant's apart; the tenant-scoped role reads neither table.
#[test]
fn the_root_is_stored_once_and_each_store_keeps_its_newest_intermediate() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let ca = store.store_lan_ca();
        assert!(ca.newest_root().await.expect("read").is_none());
        assert!(ca.insert_root(&root(1)).await.expect("insert"));
        assert!(
            !ca.insert_root(&root(2)).await.expect("insert"),
            "a root another instance stored first is not replaced"
        );
        let held = ca.newest_root().await.expect("read").expect("a root");
        assert_eq!(held.cert_der.first(), Some(&1));
        assert_eq!(held.wrapped_key.len(), 180);
        assert_eq!(held.organisation, "Test deployment");

        let store_one = "01JSTRE0000000000000000001";
        let store_two = "01JSTRE0000000000000000002";
        ca.record_intermediate(&intermediate(TENANT_A, store_one, 1_800_000_000_000))
            .await
            .expect("record");
        ca.record_intermediate(&intermediate(TENANT_A, store_one, 1_810_000_000_000))
            .await
            .expect("renew");
        ca.record_intermediate(&intermediate(TENANT_A, store_two, 1_800_000_000_000))
            .await
            .expect("record");
        ca.record_intermediate(&intermediate(TENANT_B, store_one, 1_800_000_000_000))
            .await
            .expect("record");
        let mine = ca.intermediates(TENANT_A).await.expect("read");
        assert_eq!(mine.len(), 2);
        assert_eq!(
            mine.iter()
                .find(|row| row.store_id == store_one)
                .map(|row| row.issued_at_ms),
            Some(1_810_000_000_000),
            "a renewal replaces the store's older intermediate"
        );
        assert_eq!(ca.intermediates(TENANT_B).await.expect("read").len(), 1);

        for table in ["store_lan_roots", "store_lan_intermediates"] {
            admin
                .batch_execute(&format!(
                    "SET ROLE app_tenant; SET app.tenant_id = '{TENANT_A}'"
                ))
                .await
                .expect("assume the app_tenant role");
            let read = admin.query(&format!("SELECT * FROM {table}"), &[]).await;
            admin
                .batch_execute("RESET ROLE; RESET app.tenant_id")
                .await
                .expect("reset the role");
            assert!(
                read.is_err(),
                "the tenant-scoped role is granted nothing on {table}"
            );
        }
    });
}
