// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a session resolves to, how long it lives, and ending one or all of them.

use pos_proto::determinism::ClockSource as _;
use pos_proto::time::Timestamp;

use super::super::{
    AdminRole, AdminStatus, AdminStore, IMPLICIT_OWNER_ID, NewAdminSession, SessionDenied,
    SessionMint, authenticate_session, authenticated_admin, hash_token, login,
};
use super::{
    FakeAdmin, NOW_MS, TTL, clock, cookie_header, current_code, live_expiry, mint, new_admin,
    request,
};

/// Seeds a session row directly (bypassing login), for the guard tests: created at `NOW_MS`, with
/// an idle window of `TTL` and its absolute cap at `expires_at`, owned by `admin_id`.
fn seed_session(token: &str, expires_at: Timestamp, admin_id: Option<&str>) -> NewAdminSession {
    NewAdminSession {
        token_hash: hash_token(token),
        created_at: Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"),
        expires_at,
        absolute_expires_at: expires_at,
        idle_ttl_ms: i64::try_from(TTL * 1000).expect("fits an i64"),
        admin_id: admin_id.map(str::to_owned),
        ip: None,
        user_agent: None,
    }
}

async fn seed_admin(store: &FakeAdmin, id: &str, email: &str, role: AdminRole) {
    store
        .create_admin_user(new_admin(id, email, "N", role))
        .await
        .expect("seed admin");
}

#[tokio::test]
async fn a_session_resolves_to_its_own_admins_role() {
    let store = FakeAdmin::default();
    seed_admin(&store, "id-owner", "owner@example.test", AdminRole::Owner).await;
    seed_admin(
        &store,
        "id-viewer",
        "viewer@example.test",
        AdminRole::Viewer,
    )
    .await;
    store
        .create_session(seed_session("tok-viewer", live_expiry(), Some("id-viewer")))
        .await
        .expect("seed session");

    let context = authenticated_admin(&store, &clock(), &cookie_header("tok-viewer"))
        .await
        .expect("a live session for an active admin resolves");
    assert_eq!(context.admin.id, "id-viewer");
    assert_eq!(context.admin.role, AdminRole::Viewer);
}

#[tokio::test]
async fn a_session_for_a_suspended_admin_is_refused() {
    let store = FakeAdmin::default();
    seed_admin(&store, "id-1", "a@example.test", AdminRole::Admin).await;
    store
        .set_admin_user_status("id-1", AdminStatus::Suspended)
        .await
        .expect("suspend");
    store
        .create_session(seed_session("tok", live_expiry(), Some("id-1")))
        .await
        .expect("seed session");
    assert_eq!(
        authenticated_admin(&store, &clock(), &cookie_header("tok")).await,
        Err(SessionDenied::Unauthorized),
        "a suspended admin's live session no longer authorises"
    );
}

#[tokio::test]
async fn a_session_for_a_missing_admin_is_refused() {
    let store = FakeAdmin::default();
    store
        .create_session(seed_session("tok", live_expiry(), Some("ghost")))
        .await
        .expect("seed session");
    assert_eq!(
        authenticated_admin(&store, &clock(), &cookie_header("tok")).await,
        Err(SessionDenied::Unauthorized)
    );
}

#[tokio::test]
async fn a_legacy_session_resolves_to_the_active_owner() {
    let store = FakeAdmin::default();
    seed_admin(&store, "id-owner", "owner@example.test", AdminRole::Owner).await;
    // A legacy session carries no admin_id.
    store
        .create_session(seed_session("legacy", live_expiry(), None))
        .await
        .expect("seed session");
    let context = authenticated_admin(&store, &clock(), &cookie_header("legacy"))
        .await
        .expect("a legacy session resolves to the owner");
    assert_eq!(context.admin.id, "id-owner");
    assert_eq!(context.admin.role, AdminRole::Owner);
}

#[tokio::test]
async fn a_legacy_session_on_a_pristine_store_resolves_to_the_implicit_owner() {
    let store = FakeAdmin::default(); // no admin_users rows at all
    store
        .create_session(seed_session("legacy", live_expiry(), None))
        .await
        .expect("seed session");
    let context = authenticated_admin(&store, &clock(), &cookie_header("legacy"))
        .await
        .expect("a pristine store falls back to the implicit owner");
    assert_eq!(context.admin.id, IMPLICIT_OWNER_ID);
    assert_eq!(context.admin.role, AdminRole::Owner);
}

#[tokio::test]
async fn an_absent_session_is_unauthorised() {
    let store = FakeAdmin::default();
    seed_admin(&store, "id-owner", "owner@example.test", AdminRole::Owner).await;
    assert_eq!(
        authenticated_admin(&store, &clock(), &cookie_header("never-issued")).await,
        Err(SessionDenied::Unauthorized)
    );
}

#[tokio::test]
async fn login_binds_the_new_session_to_the_owner() {
    // One enrolled admin, holding the shared test credential — so an email-less request
    // resolves to them (ADR-0119) and the minted session binds to `id-owner`.
    let store = FakeAdmin::with_admins(&[("id-owner", "owner@example.test", AdminRole::Owner)]);
    login(
        &store,
        &clock(),
        &request("a-strong-passphrase", &current_code()),
        &mint("fresh-token"),
    )
    .await
    .expect("login");
    // The guard resolves the freshly-minted session straight to the owner it was bound to.
    let context = authenticated_admin(&store, &clock(), &cookie_header("fresh-token"))
        .await
        .expect("the issued session authorises");
    assert_eq!(context.admin.id, "id-owner");
    assert_eq!(context.admin.role, AdminRole::Owner);
}

/// A mint with a short idle window inside a longer absolute cap, and no client details.
fn sliding_mint(token: &str, idle_secs: u64, absolute_secs: u64) -> SessionMint<'_> {
    SessionMint {
        token,
        idle_ttl_secs: idle_secs,
        absolute_ttl_secs: absolute_secs,
        ip: None,
        user_agent: None,
    }
}

/// An instant `ms` milliseconds past `NOW_MS`.
fn at(ms: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(NOW_MS + ms).expect("valid")
}

#[tokio::test]
async fn a_real_request_slides_the_idle_ttl_up_to_the_absolute_cap() {
    // One enrolled admin, holding the shared test credential — so an email-less request
    // resolves to them (ADR-0119) and the minted session binds to `id-owner`.
    let store = FakeAdmin::with_admins(&[("id-owner", "owner@example.test", AdminRole::Owner)]);
    let clock = clock();
    // Idle window 60s, absolute cap 150s — close enough that continuous activity reaches the cap.
    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &sliding_mint("tok", 60, 150),
    )
    .await
    .expect("login");

    // A real guarded request 50s in (within the idle window) slides the expiry to now + 60s = 110s.
    clock.set(at(50_000));
    authenticated_admin(&store, &clock, &cookie_header("tok"))
        .await
        .expect("a live session resolves and slides");
    // 100s in: past the original 60s boundary, but the slide moved it to 110s, so it is still live.
    clock.set(at(100_000));
    assert!(
        store
            .session_is_valid(hash_token("tok"), clock.now())
            .await
            .expect("read"),
        "a slid session outlives its original idle boundary"
    );

    // Keep acting at 100s: a slide would reach 160s, but the absolute cap clamps it to 150s.
    authenticated_admin(&store, &clock, &cookie_header("tok"))
        .await
        .expect("still live, slide clamped to the cap");
    clock.set(at(149_000));
    assert!(
        store
            .session_is_valid(hash_token("tok"), clock.now())
            .await
            .expect("read"),
        "live just under the absolute cap"
    );
    clock.set(at(150_001));
    assert!(
        !store
            .session_is_valid(hash_token("tok"), clock.now())
            .await
            .expect("read"),
        "no amount of sliding lets a session outlive its absolute cap"
    );
}

#[tokio::test]
async fn an_idle_session_times_out_and_the_poll_does_not_keep_it_alive() {
    // One enrolled admin, holding the shared test credential — so an email-less request
    // resolves to them (ADR-0119) and the minted session binds to `id-owner`.
    let store = FakeAdmin::with_admins(&[("id-owner", "owner@example.test", AdminRole::Owner)]);
    let clock = clock();
    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &sliding_mint("tok", 60, 3600),
    )
    .await
    .expect("login");

    // The liveness poll at 50s sees a live session but must not slide it.
    clock.set(at(50_000));
    authenticate_session(&store, &clock, &cookie_header("tok"))
        .await
        .expect("the poll sees a live session");

    // 61s in — past the idle window, with no *real* request to slide it — the session is gone,
    // proving the poll did not extend it.
    clock.set(at(61_000));
    assert_eq!(
        authenticate_session(&store, &clock, &cookie_header("tok")).await,
        Err(SessionDenied::Unauthorized),
        "an idle session times out; the liveness poll does not keep it alive"
    );
}

#[tokio::test]
async fn an_admin_lists_and_revokes_only_their_own_sessions() {
    let store = FakeAdmin::default();
    // Two sessions for one admin, one for another — seeded directly (login is single-use per code).
    store
        .create_session(seed_session("mine-a", live_expiry(), Some("id-1")))
        .await
        .expect("seed");
    store
        .create_session(seed_session("mine-b", live_expiry(), Some("id-1")))
        .await
        .expect("seed");
    store
        .create_session(seed_session("theirs", live_expiry(), Some("id-2")))
        .await
        .expect("seed");

    let now = clock().now();
    let mine = store.list_admin_sessions("id-1", now).await.expect("list");
    assert_eq!(mine.len(), 2, "an admin sees only their own sessions");

    // Revoking one of mine is scoped and removes exactly that one.
    assert!(
        store
            .revoke_admin_session("id-1", hash_token("mine-a"))
            .await
            .expect("revoke")
    );
    assert_eq!(
        store
            .list_admin_sessions("id-1", now)
            .await
            .expect("list")
            .len(),
        1
    );

    // I cannot revoke another admin's session: the handle is theirs, so it is a no-op for me.
    assert!(
        !store
            .revoke_admin_session("id-1", hash_token("theirs"))
            .await
            .expect("revoke"),
        "revocation is scoped to the caller's own sessions"
    );
    assert_eq!(
        store
            .list_admin_sessions("id-2", now)
            .await
            .expect("list")
            .len(),
        1,
        "the other admin's session is untouched"
    );
}

#[tokio::test]
async fn revoke_others_keeps_the_current_session_only() {
    let store = FakeAdmin::default();
    for token in ["current", "phone", "laptop"] {
        store
            .create_session(seed_session(token, live_expiry(), Some("id-1")))
            .await
            .expect("seed");
    }
    // "Sign out everywhere else" leaves exactly the current session.
    let revoked = store
        .revoke_other_admin_sessions("id-1", hash_token("current"))
        .await
        .expect("revoke others");
    assert_eq!(revoked, 2, "the two other sessions were revoked");

    let now = clock().now();
    let remaining = store.list_admin_sessions("id-1", now).await.expect("list");
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].token_hash,
        hash_token("current"),
        "the current session survives sign-out-everywhere-else"
    );
}

#[tokio::test]
async fn login_records_the_client_ip_and_user_agent_for_the_session_list() {
    // One enrolled admin, holding the shared test credential — so an email-less request
    // resolves to them (ADR-0119) and the minted session binds to `id-owner`.
    let store = FakeAdmin::with_admins(&[("id-owner", "owner@example.test", AdminRole::Owner)]);
    let clock = clock();
    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &SessionMint {
            token: "tok",
            idle_ttl_secs: 60,
            absolute_ttl_secs: 3600,
            ip: Some("203.0.113.7"),
            user_agent: Some("Mozilla/5.0 (console)"),
        },
    )
    .await
    .expect("login");

    let sessions = store
        .list_admin_sessions("id-owner", clock.now())
        .await
        .expect("list");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(
        sessions[0].user_agent.as_deref(),
        Some("Mozilla/5.0 (console)")
    );
}
