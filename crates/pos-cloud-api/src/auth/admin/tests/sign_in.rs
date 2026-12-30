// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Signing in: whose session it is, which factors it takes and what it refuses.

use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;
use pos_proto::time::Timestamp;

use super::super::{
    AdminRole, AdminStatus, AdminStore, IMPLICIT_OWNER_EMAIL, IMPLICIT_OWNER_ID, LoginDenied,
    LoginRequest, SessionDenied, authenticate_session, authenticated_admin, hash_token, login,
    logout,
};
use super::{
    FakeAdmin, NOW_MS, TTL, clock, cookie_header, current_code, mint, recovery, recovery_request,
    request,
};

/// A sign-in request naming who is signing in — the shape a multi-admin installation sends.
fn request_as(email: &str, password: &str, totp_code: &str) -> LoginRequest {
    LoginRequest {
        email: Some(email.to_owned()),
        ..request(password, totp_code)
    }
}

#[tokio::test]
async fn a_correct_login_issues_a_session_the_guard_then_accepts() {
    let store = FakeAdmin::provisioned();
    let clock = clock();

    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &mint("session-token-abc"),
    )
    .await
    .expect("both factors are correct");

    // The guard accepts the issued token, and refuses a token it never minted.
    authenticate_session(&store, &clock, &cookie_header("session-token-abc"))
        .await
        .expect("the issued session is live");
    assert_eq!(
        authenticate_session(&store, &clock, &cookie_header("some-other-token")).await,
        Err(SessionDenied::Unauthorized),
        "a token the store never issued names no session"
    );
}

#[tokio::test]
async fn a_wrong_password_and_a_wrong_code_are_the_same_refusal() {
    let store = FakeAdmin::provisioned();
    let clock = clock();

    assert_eq!(
        login(
            &store,
            &clock,
            &request("wrong-passphrase", &current_code()),
            &mint("t1"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "a wrong password is a generic refusal"
    );
    assert_eq!(
        login(
            &store,
            &clock,
            &request("a-strong-passphrase", "000000"),
            &mint("t2"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "a wrong code is the same generic refusal — the two cannot be told apart"
    );
}

#[tokio::test]
async fn a_totp_code_cannot_be_replayed_to_mint_a_second_session() {
    let store = FakeAdmin::provisioned();
    let clock = clock();
    let code = current_code();

    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &code),
        &mint("first"),
    )
    .await
    .expect("first login");
    let burned = store.recorded_step().expect("a step was recorded");

    // The same code again — the step is now spent, so it is a replay and refused generically.
    assert_eq!(
        login(
            &store,
            &clock,
            &request("a-strong-passphrase", &code),
            &mint("second"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "a replayed code cannot mint a second session"
    );
    assert_eq!(
        store.recorded_step(),
        Some(burned),
        "the recorded step did not move on a refused login"
    );
}

#[tokio::test]
async fn a_store_outage_is_retryable_not_a_denial() {
    let store = FakeAdmin::unavailable();
    let clock = clock();
    assert_eq!(
        login(
            &store,
            &clock,
            &request("a-strong-passphrase", &current_code()),
            &mint("t"),
        )
        .await,
        Err(LoginDenied::StoreUnavailable),
        "a store outage must not masquerade as a bad credential"
    );
}

#[tokio::test]
async fn a_login_against_an_unprovisioned_admin_is_a_generic_refusal() {
    let store = FakeAdmin::default();
    let clock = clock();
    assert_eq!(
        login(
            &store,
            &clock,
            &request("a-strong-passphrase", &current_code()),
            &mint("t"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "an absent admin is the same generic 401, never a distinct 'not provisioned'"
    );
}

#[tokio::test]
async fn an_expired_session_is_unauthorised() {
    let store = FakeAdmin::provisioned();
    let clock = clock();
    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &mint("expiring"),
    )
    .await
    .expect("login");

    // Move the clock past the one-hour TTL: the same cookie now names an expired session.
    let past_ttl_ms = NOW_MS + i64::try_from((TTL + 1) * 1000).expect("fits an i64");
    clock.set(Timestamp::from_milliseconds_since_epoch(past_ttl_ms).expect("valid"));
    assert_eq!(
        authenticate_session(&store, &clock, &cookie_header("expiring")).await,
        Err(SessionDenied::Unauthorized),
        "a session past its TTL no longer authenticates"
    );
}

#[tokio::test]
async fn logout_revokes_the_session_and_is_idempotent() {
    let store = FakeAdmin::provisioned();
    let clock = clock();
    login(
        &store,
        &clock,
        &request("a-strong-passphrase", &current_code()),
        &mint("live"),
    )
    .await
    .expect("login");

    logout(&store, &cookie_header("live"))
        .await
        .expect("revoke");
    assert_eq!(
        authenticate_session(&store, &clock, &cookie_header("live")).await,
        Err(SessionDenied::Unauthorized),
        "a revoked session no longer authenticates"
    );
    // No cookie at all still succeeds, so the logout route can always clear the client cookie.
    logout(&store, &HeaderMap::new())
        .await
        .expect("logout with no cookie is a no-op");
}

#[test]
fn a_missing_session_cookie_is_unauthorised_and_the_request_debug_hides_the_password() {
    assert_eq!(
        LoginDenied::Invalid.into_response().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        LoginDenied::StoreUnavailable.into_response().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        SessionDenied::Unauthorized.into_response().status(),
        StatusCode::UNAUTHORIZED
    );

    let rendered = format!("{:?}", request("hunter2", "123456"));
    assert!(
        !rendered.contains("hunter2"),
        "the password leaked into Debug: {rendered}"
    );
}

#[test]
fn the_token_hash_is_stable_and_not_the_token() {
    let hash = hash_token("session-token-abc");
    assert_eq!(hash, hash_token("session-token-abc"), "hashing is stable");
    assert_ne!(
        hash,
        hash_token("session-token-abd"),
        "a different token hashes differently"
    );
}

/// Two admins, each holding the shared test credential: the owner every installation already has
/// and an invited admin. The shape the whole record is about.
fn two_admins() -> FakeAdmin {
    FakeAdmin::with_admins(&[
        (IMPLICIT_OWNER_ID, IMPLICIT_OWNER_EMAIL, AdminRole::Owner),
        ("id-invited", "invited@example.test", AdminRole::Ops),
    ])
}

#[tokio::test]
async fn an_invited_admin_can_sign_in_at_all() {
    // The defect ADR-0119 exists for. `admin_users.password_phc` has been written for every
    // invited admin since the invitation route shipped, and login read the single `super_admin`
    // row instead — so every screen in `/admins` described a capability that did not exist.
    let store = two_admins();
    let clock = clock();
    login(
        &store,
        &clock,
        &request_as(
            "invited@example.test",
            "a-strong-passphrase",
            &current_code(),
        ),
        &mint("invited-token"),
    )
    .await
    .expect("an invited admin signs in with their own credential");
    let context = authenticated_admin(&store, &clock, &cookie_header("invited-token"))
        .await
        .expect("the issued session authorises");
    assert_eq!(context.admin.id, "id-invited");
    assert_eq!(context.admin.role, AdminRole::Ops);
}

#[tokio::test]
async fn the_session_belongs_to_whoever_authenticated_not_to_the_first_owner() {
    // The second, worse consequence. `acting_owner_id` returned the *first active owner*
    // whoever signed in, so on a two-admin installation the audit trail (ADR-0069) attributed
    // every action to a coin flip. Nothing warned, because the session was perfectly valid.
    let store = two_admins();
    let clock = clock();
    login(
        &store,
        &clock,
        &request_as(
            "invited@example.test",
            "a-strong-passphrase",
            &current_code(),
        ),
        &mint("ops-token"),
    )
    .await
    .expect("login");
    let context = authenticated_admin(&store, &clock, &cookie_header("ops-token"))
        .await
        .expect("live session");
    assert_ne!(
        context.admin.id, IMPLICIT_OWNER_ID,
        "the session must not be attributed to the owner who did not sign in"
    );
    assert_eq!(context.admin.id, "id-invited");
}

#[tokio::test]
async fn one_admins_sign_in_does_not_burn_the_others_totp_step() {
    // Why the step is per-admin (ADR-0119 §5). Burning it globally would refuse a second
    // admin's perfectly valid code in the same 30-second window as a replay — an availability
    // bug that appears exactly when per-admin login starts being used.
    let store = two_admins();
    let clock = clock();
    login(
        &store,
        &clock,
        &request_as(
            "invited@example.test",
            "a-strong-passphrase",
            &current_code(),
        ),
        &mint("ops-token"),
    )
    .await
    .expect("the first admin signs in");
    assert!(store.recorded_step_for("id-invited").is_some());
    assert_eq!(
        store.recorded_step_for(IMPLICIT_OWNER_ID),
        None,
        "the other admin's step must be untouched"
    );
    // The same instant, the same code, the other admin: valid, not a replay.
    login(
        &store,
        &clock,
        &request_as(IMPLICIT_OWNER_EMAIL, "a-strong-passphrase", &current_code()),
        &mint("owner-token"),
    )
    .await
    .expect("the second admin signs in in the same window");
    assert_eq!(
        store.recorded_legacy_step(),
        None,
        "the legacy single-row column is no longer what sign-in writes"
    );
}

#[tokio::test]
async fn an_omitted_email_signs_the_single_admin_in() {
    // The compatibility half of the decision. Every installation today has one admin whose
    // address is the synthetic placeholder nobody has seen and no route can change, so the
    // request shape they send today must keep working on the day this deploys.
    let store = FakeAdmin::provisioned();
    login(
        &store,
        &clock(),
        &request("a-strong-passphrase", &current_code()),
        &mint("no-email"),
    )
    .await
    .expect("an email-less sign-in resolves to the single admin");
}

#[tokio::test]
async fn an_omitted_email_is_refused_once_a_second_admin_exists() {
    // And the half that makes it retire itself: the fallback stops the moment "the one admin"
    // becomes the wrong answer. A generic refusal, so it reveals no admin count.
    let store = two_admins();
    assert_eq!(
        login(
            &store,
            &clock(),
            &request("a-strong-passphrase", &current_code()),
            &mint("ambiguous"),
        )
        .await,
        Err(LoginDenied::Invalid)
    );
}

#[tokio::test]
async fn a_blank_email_is_the_same_as_an_omitted_one() {
    // A form that submits `""` for an untouched input must not be told it named an admin
    // called "" — it must take the single-admin path.
    let store = FakeAdmin::provisioned();
    login(
        &store,
        &clock(),
        &request_as("   ", "a-strong-passphrase", &current_code()),
        &mint("blank-email"),
    )
    .await
    .expect("a blank email takes the omitted-email path");
}

#[tokio::test]
async fn an_unknown_email_is_the_same_generic_refusal_as_a_wrong_password() {
    let store = two_admins();
    assert_eq!(
        login(
            &store,
            &clock(),
            &request_as(
                "nobody@example.test",
                "a-strong-passphrase",
                &current_code()
            ),
            &mint("unknown"),
        )
        .await,
        Err(LoginDenied::Invalid),
        "whether an address exists is not a distinction worth handing out"
    );
}

#[tokio::test]
async fn a_suspended_admin_cannot_sign_in() {
    // Suspended keeps the row and its history but refuses new sessions — the off-boarding path
    // that does not destroy the audit trail. Same generic refusal, so it does not confirm the
    // address either.
    let store = two_admins();
    store
        .set_admin_user_status("id-invited", AdminStatus::Suspended)
        .await
        .expect("suspend");
    assert_eq!(
        login(
            &store,
            &clock(),
            &request_as(
                "invited@example.test",
                "a-strong-passphrase",
                &current_code()
            ),
            &mint("suspended"),
        )
        .await,
        Err(LoginDenied::Invalid)
    );
}

#[tokio::test]
async fn an_email_matches_case_insensitively() {
    // One account per address regardless of case, exactly as the `lower(email)` unique index
    // enforces — so an operator typing their address capitalised is not locked out.
    let store = two_admins();
    login(
        &store,
        &clock(),
        &request_as(
            "Invited@Example.TEST",
            "a-strong-passphrase",
            &current_code(),
        ),
        &mint("cased"),
    )
    .await
    .expect("a capitalised address is the same identity");
}

#[tokio::test]
async fn a_store_with_no_admin_at_all_refuses_rather_than_admitting_anyone() {
    let store = FakeAdmin::default();
    assert_eq!(
        login(
            &store,
            &clock(),
            &request("a-strong-passphrase", &current_code()),
            &mint("nobody"),
        )
        .await,
        Err(LoginDenied::Invalid)
    );
}

#[tokio::test]
async fn a_recovery_code_consumes_the_signing_in_admins_own_code() {
    // Before ADR-0119 the code consumed was the first owner's, whoever presented it — so an
    // invited admin's recovery codes were unreachable and the owner's were spendable by them.
    let store = two_admins();
    store
        .store_recovery_codes("id-invited", vec![recovery("r1", "let-me-in")])
        .await
        .expect("store");
    let clock = clock();
    login(
        &store,
        &clock,
        &LoginRequest {
            email: Some("invited@example.test".to_owned()),
            ..recovery_request("a-strong-passphrase", "let-me-in")
        },
        &mint("recovered"),
    )
    .await
    .expect("recovery sign-in");
    let context = authenticated_admin(&store, &clock, &cookie_header("recovered"))
        .await
        .expect("live session");
    assert_eq!(context.admin.id, "id-invited");
    assert_eq!(
        store
            .count_recovery_codes("id-invited")
            .await
            .expect("count"),
        0,
        "the code is burned"
    );
    assert_eq!(
        store
            .count_recovery_codes(IMPLICIT_OWNER_ID)
            .await
            .expect("count"),
        0,
        "and the other admin never had one to lose"
    );
}

#[tokio::test]
async fn login_request_debug_still_redacts_the_password_while_naming_the_admin() {
    let rendered = format!(
        "{:?}",
        request_as("someone@example.test", "a-strong-passphrase", "123456")
    );
    assert!(
        !rendered.contains("a-strong-passphrase"),
        "the password leaked into Debug: {rendered}"
    );
    // The email is the identity, and it is what a log needs to attribute a failed attempt.
    assert!(rendered.contains("someone@example.test"));
}
