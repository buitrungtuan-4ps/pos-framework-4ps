// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Console accounts: creating, finding, their role and their status.

use super::super::{AdminRole, AdminStatus, AdminStore};
use super::{FakeAdmin, new_admin};

#[tokio::test]
async fn admin_users_are_created_listed_and_fetched() {
    let store = FakeAdmin::default();
    assert!(
        store
            .create_admin_user(new_admin(
                "id-owner",
                "owner@example.test",
                "Owner",
                AdminRole::Owner
            ))
            .await
            .expect("store up")
    );
    assert!(
        store
            .create_admin_user(new_admin(
                "id-ops",
                "ops@example.test",
                "Ops",
                AdminRole::Ops
            ))
            .await
            .expect("store up")
    );

    assert_eq!(store.list_admin_users().await.expect("list").len(), 2);

    let fetched = store
        .get_admin_user("id-ops")
        .await
        .expect("get")
        .expect("present");
    assert_eq!(fetched.email, "ops@example.test");
    assert_eq!(fetched.role, AdminRole::Ops);
    assert_eq!(
        fetched.status,
        AdminStatus::Active,
        "a freshly created admin starts active"
    );
    assert!(
        store
            .get_admin_user("id-nobody")
            .await
            .expect("get")
            .is_none()
    );
}

#[tokio::test]
async fn a_duplicate_email_is_refused_case_insensitively() {
    let store = FakeAdmin::default();
    assert!(
        store
            .create_admin_user(new_admin(
                "id-1",
                "Person@Example.test",
                "P",
                AdminRole::Admin
            ))
            .await
            .expect("store up")
    );
    assert!(
        !store
            .create_admin_user(new_admin(
                "id-2",
                "person@example.test",
                "P2",
                AdminRole::Viewer
            ))
            .await
            .expect("store up"),
        "the same address in a different case is the same identity"
    );
    assert_eq!(store.list_admin_users().await.expect("list").len(), 1);
}

#[tokio::test]
async fn find_by_email_is_case_insensitive() {
    let store = FakeAdmin::default();
    store
        .create_admin_user(new_admin(
            "id-1",
            "boss@example.test",
            "Boss",
            AdminRole::Owner,
        ))
        .await
        .expect("store up");
    let found = store
        .find_admin_user_by_email("BOSS@EXAMPLE.TEST")
        .await
        .expect("find")
        .expect("present");
    assert_eq!(found.id, "id-1");
    assert!(
        store
            .find_admin_user_by_email("nobody@example.test")
            .await
            .expect("find")
            .is_none()
    );
}

#[tokio::test]
async fn role_and_status_updates_apply_and_a_missing_id_is_false() {
    let store = FakeAdmin::default();
    store
        .create_admin_user(new_admin("id-1", "a@example.test", "A", AdminRole::Viewer))
        .await
        .expect("store up");
    assert!(
        store
            .set_admin_user_role("id-1", AdminRole::Admin)
            .await
            .expect("store up")
    );
    assert!(
        store
            .set_admin_user_status("id-1", AdminStatus::Suspended)
            .await
            .expect("store up")
    );
    let user = store
        .get_admin_user("id-1")
        .await
        .expect("get")
        .expect("present");
    assert_eq!(user.role, AdminRole::Admin);
    assert_eq!(user.status, AdminStatus::Suspended);

    assert!(
        !store
            .set_admin_user_role("id-nobody", AdminRole::Ops)
            .await
            .expect("store up"),
        "updating a role for a missing id changes nothing"
    );
    assert!(
        !store
            .set_admin_user_status("id-nobody", AdminStatus::Active)
            .await
            .expect("store up")
    );
}

#[tokio::test]
async fn count_active_owners_tracks_role_and_status() {
    let store = FakeAdmin::default();
    assert_eq!(store.count_active_owners().await.expect("count"), 0);
    for (id, email, role) in [
        ("id-1", "o1@example.test", AdminRole::Owner),
        ("id-2", "o2@example.test", AdminRole::Owner),
        ("id-3", "a@example.test", AdminRole::Admin),
    ] {
        store
            .create_admin_user(new_admin(id, email, "N", role))
            .await
            .expect("store up");
    }
    assert_eq!(store.count_active_owners().await.expect("count"), 2);

    // Suspending one owner and demoting the other would leave zero active owners — the count is
    // what a caller consults to refuse that last step.
    store
        .set_admin_user_status("id-1", AdminStatus::Suspended)
        .await
        .expect("store up");
    assert_eq!(store.count_active_owners().await.expect("count"), 1);
    store
        .set_admin_user_role("id-2", AdminRole::Admin)
        .await
        .expect("store up");
    assert_eq!(store.count_active_owners().await.expect("count"), 0);
}

#[tokio::test]
async fn a_store_outage_surfaces_on_the_multi_admin_methods() {
    let store = FakeAdmin::unavailable();
    assert!(store.list_admin_users().await.is_err());
    assert!(
        store
            .create_admin_user(new_admin("id-1", "a@example.test", "A", AdminRole::Ops))
            .await
            .is_err()
    );
    assert!(store.count_active_owners().await.is_err());
}

#[test]
fn role_and_status_tokens_round_trip() {
    for role in AdminRole::ALL {
        assert_eq!(AdminRole::from_token(role.as_token()), Some(*role));
    }
    assert_eq!(
        AdminRole::from_token("root"),
        None,
        "an unknown role fails closed"
    );

    assert_eq!(
        AdminStatus::from_token(AdminStatus::Active.as_token()),
        Some(AdminStatus::Active)
    );
    assert_eq!(
        AdminStatus::from_token(AdminStatus::Suspended.as_token()),
        Some(AdminStatus::Suspended)
    );
    assert_eq!(AdminStatus::from_token("nope"), None);
}

#[test]
fn new_admin_user_debug_redacts_the_credential() {
    let rendered = format!(
        "{:?}",
        new_admin("id-1", "a@example.test", "A", AdminRole::Owner)
    );
    assert!(
        !rendered.contains("argon2id") && !rendered.contains("not-a-real-totp-secret"),
        "a secret leaked into Debug: {rendered}"
    );
    assert!(rendered.contains("<redacted>"));
}
