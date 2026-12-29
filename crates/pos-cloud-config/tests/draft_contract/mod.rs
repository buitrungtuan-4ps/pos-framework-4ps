// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `ConfigDrafts` contract (ADR-0331), held by the in-memory store and by PostgreSQL.

#![allow(
    clippy::expect_used,
    reason = "test scaffolding: a failed store call is the test's failure"
)]

use pos_cloud_config::config_drafts::{ConfigDraft, ConfigDrafts};
use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

fn draft(node: &str, enabled: &str, saved_by: &str) -> ConfigDraft {
    ConfigDraft {
        node: node.to_owned(),
        body: serde_json::json!({ "enabled": [enabled] }),
        node_keys: vec![node.to_owned()],
        base_version_id: Some(ConfigVersionId::new(Ulid::from_u128(7))),
        saved_by: saved_by.to_owned(),
        save_time: Timestamp::from_milliseconds_since_epoch(1_800_000_000_000).expect("a time"),
    }
}

/// Saving replaces, listing is per store in node order, a delete says whether there was a draft,
/// a store's drafts go together, and a tenant never reads another's. `seed` keeps one run's ids
/// apart from another's in a shared database.
pub(crate) async fn holds(drafts: &dyn ConfigDrafts, seed: u128) {
    let tenant = TenantId::new(Ulid::from_u128(seed + 1));
    let other_tenant = TenantId::new(Ulid::from_u128(seed + 2));
    let store = StoreId::new(Ulid::from_u128(seed + 3));
    let other_store = StoreId::new(Ulid::from_u128(seed + 4));

    drafts
        .put(tenant, store, &draft("tender", "CASH", "a"))
        .await
        .expect("save");
    drafts
        .put(tenant, store, &draft("channels", "DINE_IN", "a"))
        .await
        .expect("save");
    drafts
        .put(tenant, store, &draft("channels", "TAKEAWAY", "b"))
        .await
        .expect("save again");
    drafts
        .put(tenant, other_store, &draft("qr", "x", "a"))
        .await
        .expect("save elsewhere");
    // The eighth node (ADR-0343) is kept like the other seven.
    drafts
        .put(
            tenant,
            store,
            &draft("origins", "https://app.example.test", "a"),
        )
        .await
        .expect("save origins");

    let listed = drafts.list(tenant, store).await.expect("list");
    assert_eq!(
        listed.iter().map(|d| d.node.as_str()).collect::<Vec<_>>(),
        ["channels", "origins", "tender"],
        "one draft per node, in node order, and only this store's"
    );
    assert_eq!(
        listed[0],
        draft("channels", "TAKEAWAY", "b"),
        "the later save replaced the first, whole"
    );
    assert!(
        drafts
            .list(other_tenant, store)
            .await
            .expect("list")
            .is_empty(),
        "another tenant reads nothing"
    );
    assert!(
        !drafts
            .delete(other_tenant, store, "tender")
            .await
            .expect("delete"),
        "another tenant deletes nothing"
    );

    let replaced = draft("channels", "DINE_IN", "a");
    let (outdated, current) = (
        drafts.delete_saved(tenant, store, &replaced).await,
        drafts.delete_saved(tenant, store, &listed[0]).await,
    );
    assert!(
        !outdated.expect("delete the replaced one"),
        "a draft saved over the one named stays"
    );
    assert!(current.expect("delete the current one"));
    drafts
        .put(tenant, store, &listed[0])
        .await
        .expect("save it back");

    assert!(
        drafts
            .delete(tenant, store, "tender")
            .await
            .expect("delete")
    );
    assert!(
        !drafts
            .delete(tenant, store, "tender")
            .await
            .expect("delete again"),
        "deleting what is not there is no error"
    );
    assert_eq!(drafts.list(tenant, store).await.expect("list").len(), 2);

    assert_eq!(
        drafts.delete_store(tenant, store).await.expect("archive"),
        2
    );
    assert!(drafts.list(tenant, store).await.expect("list").is_empty());
    assert_eq!(
        drafts.list(tenant, other_store).await.expect("list").len(),
        1,
        "another store keeps its drafts"
    );
}
