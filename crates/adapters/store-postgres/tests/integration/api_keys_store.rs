// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The scoped per-tenant API-key store (ADR-0037).

use store_postgres::NewApiKeyRow;

use super::{block_on, prepared};

/// A key of tenant `AA` with an obviously fake hash, as the cloud would insert it.
fn new_key<'row>(
    id: &'row str,
    store_id: Option<&'row str>,
    scopes: &'row [String],
    label: Option<&'row str>,
    allowed_networks: &'row [String],
) -> NewApiKeyRow<'row> {
    NewApiKeyRow {
        id,
        tenant_id: "TENANT000000000000000000AA",
        store_id,
        secret_hash: &[3_u8; 32],
        scopes,
        expires_at_ms: None,
        label,
        allowed_networks,
    }
}

/// Insert reads back by id, lists by tenant without the secret, and revoke is idempotent.
#[test]
fn insert_fetch_list_and_revoke_round_trip() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let keys = store.api_keys();
        // Two names, one of which this build does not know: the adapter stores whatever it is
        // given and the domain drops unknown names on the way back out (`Scope::from_wire`), so
        // a key issued by a newer cloud round-trips through an older one without loss.
        let scopes = vec!["read_rollups".to_owned(), "read_config".to_owned()];

        let networks = vec!["192.0.2.0/24".to_owned()];
        keys.insert(&new_key(
            "KEY0000000000000000000001",
            Some("STORE0000000000000000000A"),
            &scopes,
            Some("Acme Delivery"),
            &networks,
        ))
        .await
        .expect("insert the key");
        // A second key in the same tenant, bound to no store — the tenant-wide integration key
        // (S1). Both shapes must round-trip, because the guard that reads `store_id` treats
        // `NULL` and a store id as different authorities, not as a present-or-missing detail.
        keys.insert(&new_key(
            "KEY0000000000000000000002",
            None,
            &scopes,
            None,
            &[],
        ))
        .await
        .expect("insert the tenant-wide key");

        let row = keys
            .fetch("KEY0000000000000000000001")
            .await
            .expect("fetch")
            .expect("the inserted key is present");
        assert_eq!(row.tenant_id, "TENANT000000000000000000AA");
        assert_eq!(
            row.store_id.as_deref(),
            Some("STORE0000000000000000000A"),
            "a store's key round-trips the store it is bound to"
        );
        assert_eq!(row.secret_hash, vec![3_u8; 32]);
        assert!(!row.revoked, "a fresh key is live");
        assert_eq!(row.expires_at_ms, None);
        assert_eq!(row.label.as_deref(), Some("Acme Delivery"));
        assert_eq!(row.allowed_networks, networks, "the networks round-trip");

        let tenant_wide = keys
            .fetch("KEY0000000000000000000002")
            .await
            .expect("fetch")
            .expect("the tenant-wide key is present");
        assert_eq!(
            tenant_wide.store_id, None,
            "a tenant-wide key reads back bound to no store"
        );
        assert_eq!(tenant_wide.label, None);
        assert!(
            tenant_wide.allowed_networks.is_empty(),
            "a key with no networks reads back with none: any address"
        );

        let listed = keys
            .list_for_tenant("TENANT000000000000000000AA")
            .await
            .expect("list");
        assert_eq!(listed.len(), 2);
        let only = listed
            .iter()
            .find(|key| key.id == "KEY0000000000000000000001")
            .expect("the store-bound key is listed");
        assert_eq!(only.scopes, scopes, "the granted scopes are listed");
        assert_eq!(only.label.as_deref(), Some("Acme Delivery"));
        assert_eq!(only.allowed_networks, networks);
        assert_eq!(
            only.store_id.as_deref(),
            Some("STORE0000000000000000000A"),
            "the listing says which store a key belongs to"
        );

        // Another tenant sees nothing.
        let other = keys
            .list_for_tenant("TENANT000000000000000000BB")
            .await
            .expect("list other");
        assert!(other.is_empty(), "the listing is scoped to the tenant");

        // Revoke: the first call changes a row, the second is a no-op, and the key reads revoked.
        assert!(
            keys.revoke("KEY0000000000000000000001")
                .await
                .expect("revoke")
        );
        assert!(
            !keys
                .revoke("KEY0000000000000000000001")
                .await
                .expect("revoke again"),
            "revoking an already-revoked key changes nothing"
        );
        let row = keys
            .fetch("KEY0000000000000000000001")
            .await
            .expect("fetch")
            .expect("still present");
        assert!(row.revoked, "the key now reads revoked");
    });
}

/// Cutting an expiry brings it forward, never back, and skips a revoked key (ADR-0287 decision 4).
#[test]
fn cut_expiry_only_ever_shortens_a_live_key() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let keys = store.api_keys();
        let scopes = vec!["place_orders".to_owned()];
        for id in ["KEY0000000000000000000003", "KEY0000000000000000000004"] {
            keys.insert(&new_key(id, None, &scopes, Some("Acme"), &[]))
                .await
                .expect("insert");
        }
        assert!(
            keys.cut_expiry("KEY0000000000000000000003", 5_000)
                .await
                .expect("cut")
        );
        assert!(
            keys.cut_expiry("KEY0000000000000000000003", 9_000)
                .await
                .expect("cut later")
        );
        let cut = keys
            .fetch("KEY0000000000000000000003")
            .await
            .expect("fetch")
            .expect("present");
        assert_eq!(cut.expires_at_ms, Some(5_000), "a later cut never extends");

        assert!(
            keys.revoke("KEY0000000000000000000004")
                .await
                .expect("revoke")
        );
        assert!(
            !keys
                .cut_expiry("KEY0000000000000000000004", 1_000)
                .await
                .expect("cut revoked"),
            "a revoked key is not cut"
        );
    });
}
