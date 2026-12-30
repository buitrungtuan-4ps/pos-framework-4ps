// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Recovery codes, a new second factor, and invitations.

use pos_proto::determinism::ClockSource as _;
use pos_proto::time::Timestamp;

use super::super::{
    AdminRole, AdminStore, IMPLICIT_OWNER_ID, LoginDenied, NewAdminInvite, authenticated_admin,
    hash_recovery_code, hash_token, login,
};
use super::{
    FakeAdmin, NOW_MS, clock, cookie_header, current_code, live_expiry, mint, recovery,
    recovery_request, request,
};

#[tokio::test]
async fn recovery_codes_store_count_and_burn_single_use() {
    let store = FakeAdmin::default();
    store
        .store_recovery_codes(
            "id-1",
            vec![
                recovery("r1", "aaaa-bbbb"),
                recovery("r2", "cccc-dddd"),
                recovery("r3", "eeee-ffff"),
            ],
        )
        .await
        .expect("store");
    assert_eq!(store.count_recovery_codes("id-1").await.expect("count"), 3);

    // Consuming normalises the input, so typing it without dashes and upper-cased still matches.
    assert!(
        store
            .consume_recovery_code("id-1", hash_recovery_code("AAAABBBB"), clock().now())
            .await
            .expect("consume")
    );
    assert_eq!(store.count_recovery_codes("id-1").await.expect("count"), 2);
    // Single-use: the same code cannot be spent twice.
    assert!(
        !store
            .consume_recovery_code("id-1", hash_recovery_code("aaaa-bbbb"), clock().now())
            .await
            .expect("consume"),
        "a spent code cannot be reused"
    );
    // A code that was never issued matches nothing.
    assert!(
        !store
            .consume_recovery_code("id-1", hash_recovery_code("0000-0000"), clock().now())
            .await
            .expect("consume")
    );
}

#[tokio::test]
async fn regenerating_recovery_codes_replaces_the_set() {
    let store = FakeAdmin::default();
    store
        .store_recovery_codes(
            "id-1",
            vec![recovery("r1", "old1-old1"), recovery("r2", "old2-old2")],
        )
        .await
        .expect("store");
    store
        .store_recovery_codes(
            "id-1",
            vec![
                recovery("n1", "new1-new1"),
                recovery("n2", "new2-new2"),
                recovery("n3", "new3-new3"),
            ],
        )
        .await
        .expect("regenerate");
    assert_eq!(store.count_recovery_codes("id-1").await.expect("count"), 3);
    assert!(
        !store
            .consume_recovery_code("id-1", hash_recovery_code("old1-old1"), clock().now())
            .await
            .expect("consume"),
        "regenerating invalidates the previous set"
    );
    assert!(
        store
            .consume_recovery_code("id-1", hash_recovery_code("new1-new1"), clock().now())
            .await
            .expect("consume")
    );
}

#[tokio::test]
async fn a_recovery_code_signs_in_in_place_of_totp_and_is_burned() {
    // One enrolled admin, holding the shared test credential — so an email-less request
    // resolves to them (ADR-0119) and the minted session binds to `id-owner`.
    let store = FakeAdmin::with_admins(&[("id-owner", "owner@example.test", AdminRole::Owner)]);
    store
        .store_recovery_codes("id-owner", vec![recovery("r1", "help-me-in")])
        .await
        .expect("store");
    let clock = clock();
    login(
        &store,
        &clock,
        &recovery_request("a-strong-passphrase", "help-me-in"),
        &mint("recovered"),
    )
    .await
    .expect("recovery sign-in");
    // The session is live and bound to the owner, exactly as a TOTP sign-in would be.
    let context = authenticated_admin(&store, &clock, &cookie_header("recovered"))
        .await
        .expect("the recovered session authorises");
    assert_eq!(context.admin.id, "id-owner");
    // Single-use: the same code cannot sign in a second time.
    assert_eq!(
        login(
            &store,
            &clock,
            &recovery_request("a-strong-passphrase", "help-me-in"),
            &mint("again"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "a recovery code is spent after one use"
    );
}

#[tokio::test]
async fn a_wrong_password_never_burns_a_recovery_code() {
    // One enrolled admin, holding the shared test credential — so an email-less request
    // resolves to them (ADR-0119) and the minted session binds to `id-owner`.
    let store = FakeAdmin::with_admins(&[("id-owner", "owner@example.test", AdminRole::Owner)]);
    store
        .store_recovery_codes("id-owner", vec![recovery("r1", "keep-me-safe")])
        .await
        .expect("store");
    let clock = clock();
    assert_eq!(
        login(
            &store,
            &clock,
            &recovery_request("wrong-passphrase", "keep-me-safe"),
            &mint("nope"),
        )
        .await,
        Err(LoginDenied::Invalid)
    );
    // The code survived, so a correct sign-in still spends it — a wrong password did not.
    assert_eq!(
        store.count_recovery_codes("id-owner").await.expect("count"),
        1
    );
    login(
        &store,
        &clock,
        &recovery_request("a-strong-passphrase", "keep-me-safe"),
        &mint("yes"),
    )
    .await
    .expect("a correct recovery sign-in still works");
}

#[tokio::test]
async fn rotating_the_totp_secret_resets_the_step_and_kills_old_codes() {
    let store = FakeAdmin::provisioned();
    let clock = clock();
    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &mint("first"),
    )
    .await
    .expect("login");
    assert!(store.recorded_step().is_some());

    // The *admin's own* secret — the one sign-in reads (ADR-0119 §5). Rotating the legacy
    // single-row `super_admin` secret no longer touches anybody's ability to sign in.
    store
        .rotate_admin_totp_secret(IMPLICIT_OWNER_ID, b"a-brand-new-totp-secret-value".to_vec())
        .await
        .expect("rotate");
    assert_eq!(
        store.recorded_step(),
        None,
        "a freshly enrolled secret starts from an unused step"
    );
    // A code from the replaced authenticator no longer verifies against the new secret.
    assert_eq!(
        login(
            &store,
            &clock,
            &request("a-strong-passphrase", &current_code()),
            &mint("second"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "codes from the old authenticator are dead after re-enrolment"
    );
}

fn new_invite(
    id: &str,
    email: &str,
    role: AdminRole,
    token: &str,
    expires_at: Timestamp,
) -> NewAdminInvite {
    NewAdminInvite {
        id: id.to_owned(),
        email: email.to_owned(),
        name: "N".to_owned(),
        role,
        token_hash: hash_token(token),
        invited_by: "id-owner".to_owned(),
        expires_at,
    }
}

#[tokio::test]
async fn a_pending_invite_is_found_by_its_token_and_accepted_once() {
    let store = FakeAdmin::default();
    store
        .create_invite(new_invite(
            "inv-1",
            "new@example.test",
            AdminRole::Ops,
            "tok-a",
            live_expiry(),
        ))
        .await
        .expect("create invite");

    let found = store
        .find_pending_invite_by_token(hash_token("tok-a"), clock().now())
        .await
        .expect("find")
        .expect("present");
    assert_eq!(found.id, "inv-1");
    assert_eq!(found.email, "new@example.test");
    assert_eq!(found.role, AdminRole::Ops);
    assert!(!found.accepted);

    // Claiming the invite is single-use: the first call wins, the second refuses, and it is no
    // longer pending.
    assert!(
        store
            .mark_invite_accepted("inv-1", clock().now())
            .await
            .expect("accept")
    );
    assert!(
        !store
            .mark_invite_accepted("inv-1", clock().now())
            .await
            .expect("second accept"),
        "an invite cannot be accepted twice"
    );
    assert!(
        store
            .find_pending_invite_by_token(hash_token("tok-a"), clock().now())
            .await
            .expect("find")
            .is_none(),
        "an accepted invite is no longer pending"
    );
}

#[tokio::test]
async fn an_expired_invite_is_neither_found_nor_listed() {
    let store = FakeAdmin::default();
    let past = Timestamp::from_milliseconds_since_epoch(NOW_MS - 1000).expect("valid");
    store
        .create_invite(new_invite(
            "inv-1",
            "x@example.test",
            AdminRole::Viewer,
            "tok",
            past,
        ))
        .await
        .expect("create invite");
    assert!(
        store
            .find_pending_invite_by_token(hash_token("tok"), clock().now())
            .await
            .expect("find")
            .is_none()
    );
    assert!(
        store
            .list_pending_invites(clock().now())
            .await
            .expect("list")
            .is_empty()
    );
}

#[tokio::test]
async fn a_wrong_token_finds_no_invite() {
    let store = FakeAdmin::default();
    store
        .create_invite(new_invite(
            "inv-1",
            "a@example.test",
            AdminRole::Ops,
            "right",
            live_expiry(),
        ))
        .await
        .expect("create invite");
    assert!(
        store
            .find_pending_invite_by_token(hash_token("wrong"), clock().now())
            .await
            .expect("find")
            .is_none()
    );
}

#[tokio::test]
async fn pending_invites_list_and_revoke() {
    let store = FakeAdmin::default();
    store
        .create_invite(new_invite(
            "inv-1",
            "a@example.test",
            AdminRole::Admin,
            "t1",
            live_expiry(),
        ))
        .await
        .expect("create invite");
    store
        .create_invite(new_invite(
            "inv-2",
            "b@example.test",
            AdminRole::Ops,
            "t2",
            live_expiry(),
        ))
        .await
        .expect("create invite");
    assert_eq!(
        store
            .list_pending_invites(clock().now())
            .await
            .expect("list")
            .len(),
        2
    );

    assert!(store.revoke_invite("inv-1").await.expect("revoke"));
    let pending = store
        .list_pending_invites(clock().now())
        .await
        .expect("list");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, "inv-2");
    assert!(
        !store.revoke_invite("inv-nope").await.expect("revoke"),
        "revoking an absent invite is a no-op"
    );
}
