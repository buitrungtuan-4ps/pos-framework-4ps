// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The console's security acts leave an audit entry (ADR-0069), and the entry holds ids and counts:
//! never a code, a token, a password or a secret.

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use pos_cloud::audit::{AuditEntry, AuditSink};
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::DeviceId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    ADMIN_PASSWORD, FakeActivations, FakeAdmin, FakeAudit, FakeKeys, FakeRollups, app_with_admin,
    clock, delete_with_cookie, get_with_cookie, json_body, post_json, post_with_cookie,
    provisioned_admin_as, role_session_cookie, store_id, tenant,
};

const SETUP_TOKEN: &str = "a-setup-token-for-this-test-only";

/// The console over `admin`, and the trail it writes to.
fn console(admin: FakeAdmin) -> (Router, FakeAudit) {
    let audit = FakeAudit::default();
    let app = app_with_admin(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin,
    )
    .with_admin_setup_token(Some(SETUP_TOKEN.to_owned()))
    .with_audit(Arc::new(AuditSink::new(audit.clone())));
    (http::router(app), audit)
}

/// The one entry of `action`, and that no entry of the trail holds any of `secrets`.
fn only(audit: &FakeAudit, action: &str, secrets: &[&str]) -> AuditEntry {
    let entries = audit.entries.lock().expect("lock").clone();
    let recorded = format!("{entries:?}");
    for secret in secrets {
        assert!(!recorded.contains(secret), "the trail holds a secret");
    }
    let mut of_action = entries.into_iter().filter(|entry| entry.action == action);
    let entry = of_action
        .next()
        .unwrap_or_else(|| panic!("no {action} entry: {recorded}"));
    assert!(of_action.next().is_none(), "one {action} entry: {recorded}");
    entry
}

async fn sent(
    router: &Router,
    request: axum::http::Request<axum::body::Body>,
) -> axum::response::Response {
    router.clone().oneshot(request).await.expect("route")
}

#[tokio::test]
async fn an_activation_code_issued_and_revoked_is_recorded_without_the_code() {
    let admin = FakeAdmin::default();
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let audit = FakeAudit::default();
    let router = http::activation_router(
        FakeActivations::default(),
        admin,
        clock(),
        Arc::new(AuditSink::new(audit.clone())),
    );
    let device = DeviceId::new(Ulid::from_u128(0xDECAF)).to_string();
    let slot = serde_json::json!({
        "tenant_id": tenant().to_string(), "store_id": store_id().to_string(), "device_id": device,
    });

    let issued = sent(
        &router,
        post_with_cookie("/admin/activation-codes", &slot, &cookie),
    )
    .await;
    assert_eq!(issued.status(), StatusCode::CREATED);
    let code = json_body(issued).await["activation_code"]
        .as_str()
        .expect("a code")
        .to_owned();
    let revoked = sent(
        &router,
        post_with_cookie("/admin/activation-codes/revoke", &slot, &cookie),
    )
    .await;
    assert_eq!(revoked.status(), StatusCode::OK);
    let count = json_body(revoked).await["revoked"].clone();

    let bare = code.replace('-', "");
    let issue = only(&audit, "activation_code.issue", &[&code, &bare]);
    assert_eq!(issue.entity_type, "device");
    assert_eq!(issue.entity_id, device);
    assert_eq!(issue.tenant_id, Some(tenant()));
    assert_eq!(issue.actor.admin_id, "id-owner");
    assert_eq!(
        issue.after,
        Some(serde_json::json!({ "store_id": store_id().to_string() }))
    );
    let revoke = only(&audit, "activation_code.revoke", &[]);
    assert_eq!(revoke.entity_id, device);
    assert_eq!(
        revoke.after,
        Some(serde_json::json!({ "store_id": store_id().to_string(), "revoked": count }))
    );
}

#[tokio::test]
async fn a_rollup_reset_is_recorded_against_its_store() {
    let admin = FakeAdmin::default();
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let (router, audit) = console(admin);
    let uri = format!(
        "/admin/stores/{}/rollups/reset?tenant_id={}",
        store_id(),
        tenant()
    );
    let reset = sent(
        &router,
        post_with_cookie(&uri, &serde_json::json!({}), &cookie),
    )
    .await;
    assert_eq!(reset.status(), StatusCode::NO_CONTENT);
    let entry = only(&audit, "reports.reset_rollups", &[]);
    assert_eq!(entry.entity_type, "store");
    assert_eq!(entry.entity_id, store_id().to_string());
    assert_eq!(entry.tenant_id, Some(tenant()));
}

#[tokio::test]
async fn an_accepted_invitation_is_recorded_as_the_new_administrators_act() {
    let admin = FakeAdmin::default();
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let (router, audit) = console(admin);
    let invited = sent(
        &router,
        post_with_cookie(
            "/admin/invites",
            &serde_json::json!({ "email": "new.ops@example.test", "name": "New Ops", "role": "ops" }),
            &cookie,
        ),
    )
    .await;
    let invited = json_body(invited).await;
    let token = invited["token"].as_str().expect("a token").to_owned();
    let accepted = sent(
        &router,
        post_json(
            "/admin/invites/accept",
            &serde_json::json!({ "token": token, "password": "a-strong-passphrase" }),
        ),
    )
    .await;
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let secret = json_body(accepted).await["secret_base32"]
        .as_str()
        .expect("a secret")
        .to_owned();

    let entry = only(
        &audit,
        "admin.accept_invite",
        &[&token, &secret, "a-strong-passphrase"],
    );
    assert_eq!(
        entry.entity_id,
        invited["invite_id"].as_str().expect("an id")
    );
    assert_eq!(entry.actor.role, AdminRole::Ops);
    assert_eq!(
        entry.after,
        Some(serde_json::json!({ "admin_id": entry.actor.admin_id, "role": "ops" }))
    );
}

#[tokio::test]
async fn the_first_administrators_setup_is_recorded() {
    let (router, audit) = console(FakeAdmin::default());
    let body = serde_json::json!({ "setup_token": SETUP_TOKEN, "password": ADMIN_PASSWORD });
    let done = sent(&router, post_json("/admin/setup", &body)).await;
    assert_eq!(done.status(), StatusCode::CREATED);
    let secret = json_body(done).await["secret_base32"]
        .as_str()
        .expect("a secret")
        .to_owned();
    let entry = only(
        &audit,
        "admin.setup",
        &[SETUP_TOKEN, ADMIN_PASSWORD, &secret],
    );
    assert_eq!(entry.entity_id, entry.actor.admin_id);
    assert_eq!(entry.after, Some(serde_json::json!({ "role": "owner" })));

    let refused = sent(&router, post_json("/admin/setup", &body)).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    only(&audit, "admin.setup", &[]);
}

#[tokio::test]
async fn a_new_second_factor_and_new_recovery_codes_are_recorded() {
    let admin = provisioned_admin_as("id-owner", "owner@example.test");
    let (router, audit) = console(admin);
    let cookie = crate::admin_cookie(&router).await;
    let generated = sent(
        &router,
        post_with_cookie("/admin/recovery-codes", &serde_json::json!({}), &cookie),
    )
    .await;
    let codes: Vec<String> = json_body(generated).await["codes"]
        .as_array()
        .expect("codes")
        .iter()
        .map(|code| code.as_str().expect("a code").to_owned())
        .collect();
    let refused = sent(
        &router,
        post_with_cookie(
            "/admin/totp",
            &serde_json::json!({ "password": "not-it" }),
            &cookie,
        ),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let rotated = sent(
        &router,
        post_with_cookie(
            "/admin/totp",
            &serde_json::json!({ "password": ADMIN_PASSWORD }),
            &cookie,
        ),
    )
    .await;
    assert_eq!(rotated.status(), StatusCode::OK);
    let secret = json_body(rotated).await["secret_base32"]
        .as_str()
        .expect("a secret")
        .to_owned();

    let mut secrets: Vec<&str> = codes.iter().map(String::as_str).collect();
    secrets.extend([secret.as_str(), ADMIN_PASSWORD]);
    let generated = only(&audit, "admin.generate_recovery_codes", &secrets);
    assert_eq!(generated.entity_id, "id-owner");
    assert_eq!(generated.after, Some(serde_json::json!({ "codes": 10 })));
    let rotated = only(&audit, "admin.rotate_totp", &secrets);
    assert_eq!(rotated.entity_id, "id-owner");
    assert_eq!(rotated.after, None);
}

#[tokio::test]
async fn ending_another_session_is_recorded_without_its_handle_and_signing_out_is_not() {
    let admin = FakeAdmin::default();
    let phone = role_session_cookie(&admin, AdminRole::Owner, "phone-token").await;
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "current-token").await;
    let (router, audit) = console(admin);
    let listed = json_body(sent(&router, get_with_cookie("/admin/sessions", &phone)).await).await;
    let handle = |current: bool| {
        listed
            .as_array()
            .expect("sessions")
            .iter()
            .find(|session| session["current"] == current)
            .and_then(|session| session["id"].as_str())
            .expect("a handle")
            .to_owned()
    };
    let (own, other) = (handle(false), handle(true));

    let ended = sent(
        &router,
        delete_with_cookie(&format!("/admin/sessions/{other}"), &cookie),
    )
    .await;
    assert_eq!(ended.status(), StatusCode::NO_CONTENT);
    let entry = only(&audit, "admin.revoke_session", &[&other, &own]);
    assert_eq!(entry.entity_id, "id-owner");
    assert_eq!(entry.after, Some(serde_json::json!({ "sessions": 1 })));

    let signed_out = sent(
        &router,
        delete_with_cookie(&format!("/admin/sessions/{own}"), &cookie),
    )
    .await;
    assert_eq!(signed_out.status(), StatusCode::NO_CONTENT);
    only(&audit, "admin.revoke_session", &[&own]);
}
