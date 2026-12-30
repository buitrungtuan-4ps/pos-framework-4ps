// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Optimistic concurrency on `/admin` (ADR-0094), and the registry's writes by role.

use axum::http::StatusCode;
use pos_cloud::auth::admin::{
    AdminRole, AdminStore, NewAdminSession, NewAdminUser, hash_session_token,
};
use pos_proto::time::Timestamp;
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeRegistry, NOW_MS, admin_cookie, get_with_cookie, json_body, patch_with_cookie,
    patch_with_etag, patch_with_raw_if_match, post_with_cookie, provisioned_admin, registry_app,
};

//
// Before this, every `/admin` PATCH was last-write-wins: the body carries the whole record, so an
// admin saving a form they loaded a minute ago wrote their stale copy of every *other* field back
// over whoever edited in between, and both saw success. These cover the mechanism that closes it —
// the refusal, what it protects, and the two headers a client could get wrong.

/// The defect ADR-0094 closes, end to end: a second writer holding a stale copy is refused, and the
/// first writer's edit is still there afterwards.
///
/// The second assertion is the one that matters. A `412` that still let the write through would be
/// worse than no check at all, because the caller would be told it had been stopped.
#[tokio::test]
async fn a_second_writer_holding_a_stale_version_is_refused_and_clobbers_nothing() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;

    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Placeholder" }),
            &cookie,
        ))
        .await
        .expect("route create");
    let created_body = json_body(created).await;
    let tenant_id = created_body["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();
    // Both admins load the record at the same version.
    let both_read = created_body["etag"].as_str().expect("an etag").to_owned();

    // The first admin saves.
    let first = router
        .clone()
        .oneshot(patch_with_etag(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "active" }),
            &cookie,
            &both_read,
        ))
        .await
        .expect("route the first save");
    assert_eq!(first.status(), StatusCode::OK);

    // The second admin saves, still holding the version they read before the first save.
    let second = router
        .clone()
        .oneshot(patch_with_etag(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Stale Overwrite", "status": "archived" }),
            &cookie,
            &both_read,
        ))
        .await
        .expect("route the second save");
    assert_eq!(second.status(), StatusCode::PRECONDITION_FAILED);
    let body = json_body(second).await;
    assert_eq!(body["error"]["code"], 412, "got {body}");
    assert_eq!(body["error"]["status"], "VERSION_MISMATCH");
    assert!(
        body["error"]["details"].is_null(),
        "the caller's fields were all fine; what went stale is its copy: {body}"
    );

    // And the first admin's edit survived.
    let listed = router
        .oneshot(get_with_cookie("/admin/tenants", &cookie))
        .await
        .expect("route the listing");
    let rows = json_body(listed).await;
    assert_eq!(
        rows[0]["name"], "Demo Pizza",
        "the refused write must not have applied: {rows}"
    );
    assert_eq!(
        rows[0]["status"], "active",
        "nor any other field it carried: {rows}"
    );
}

/// A list row's `etag` is the token a write sends back, unchanged.
///
/// A header cannot carry a version per row, so a list carries one per row in the body. If the two
/// forms were not the same string a client would have to know which endpoint it read from before it
/// could write, which is exactly the coupling the opaque token exists to avoid.
#[tokio::test]
async fn the_etag_a_listing_hands_out_is_the_one_a_write_sends_back() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Placeholder" }),
            &cookie,
        ))
        .await
        .expect("route create");
    let tenant_id = json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    let listed = router
        .clone()
        .oneshot(get_with_cookie("/admin/tenants", &cookie))
        .await
        .expect("route the listing");
    let rows = json_body(listed).await;
    let from_list = rows[0]["etag"].as_str().expect("a row etag").to_owned();

    let renamed = router
        .oneshot(patch_with_etag(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "active" }),
            &cookie,
            &from_list,
        ))
        .await
        .expect("route the rename");
    assert_eq!(
        renamed.status(),
        StatusCode::OK,
        "the token read from a list row is accepted verbatim as an If-Match"
    );
    // And the write answers with an `ETag` header carrying the same string as the body's `etag`,
    // so a client has one thing to remember rather than two that could drift.
    let header = renamed
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("an ETag header")
        .to_owned();
    let after = json_body(renamed).await["etag"]
        .as_str()
        .expect("an etag")
        .to_owned();
    assert_eq!(header, format!("\"{after}\""));
}

/// An absent `If-Match` is an ordinary missing-field refusal, not a status of its own.
///
/// And it is a refusal at all: treating "no opinion" as "overwrite" would leave the silent clobber
/// in place as the default for every caller that had not been updated.
#[tokio::test]
async fn a_write_without_if_match_is_refused_and_names_the_header_as_the_field() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Placeholder" }),
            &cookie,
        ))
        .await
        .expect("route create");
    let tenant_id = json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    let refused = router
        .oneshot(patch_with_cookie(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "active" }),
            &cookie,
        ))
        .await
        .expect("route the update");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["status"], "INVALID_ARGUMENT", "got {body}");
    assert_eq!(body["error"]["details"][0]["field"], "if-match");
    assert_eq!(body["error"]["details"][0]["reason"], "REQUIRED");
}

/// `If-Match: *` is refused, and refused *differently* from a malformed one.
///
/// It is the one header that would quietly restore last-write-wins while looking like compliance,
/// so the caller is told what is wrong with it rather than that it could not be parsed.
#[tokio::test]
async fn a_wildcard_if_match_is_refused_on_its_own_terms() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Placeholder" }),
            &cookie,
        ))
        .await
        .expect("route create");
    let tenant_id = json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    let refused = router
        .clone()
        .oneshot(patch_with_raw_if_match(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "active" }),
            &cookie,
            "*",
        ))
        .await
        .expect("route the update");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["details"][0]["field"], "if-match");
    assert_eq!(
        body["error"]["details"][0]["reason"], "WILDCARD_NOT_ACCEPTED",
        "distinct from INVALID_FORMAT: the header parses, it just asks for the wrong thing"
    );

    let malformed = router
        .oneshot(patch_with_raw_if_match(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "active" }),
            &cookie,
            "W/\"1\"",
        ))
        .await
        .expect("route the update");
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
    let body = json_body(malformed).await;
    assert_eq!(body["error"]["details"][0]["reason"], "INVALID_FORMAT");
}

/// Seeds a console admin of `role` and a live session bound to it, returning the `name=value` cookie
/// that names that session — the way a specific-role caller is simulated end-to-end (ADR-0067).
pub(crate) async fn role_session_cookie(admin: &FakeAdmin, role: AdminRole, token: &str) -> String {
    let id = format!("id-{}", role.as_token());
    admin
        .create_admin_user(NewAdminUser {
            id: id.clone(),
            email: format!("{}@example.test", role.as_token()),
            name: "N".to_owned(),
            role,
            password_phc: "$argon2id$not-a-real-hash".to_owned(),
            totp_secret: b"not-a-real-totp-secret".to_vec(),
        })
        .await
        .expect("seed admin");
    let expiry = Timestamp::from_milliseconds_since_epoch(NOW_MS + 3_600_000).expect("valid");
    admin
        .create_session(NewAdminSession {
            token_hash: hash_session_token(token),
            created_at: Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"),
            expires_at: expiry,
            absolute_expires_at: expiry,
            idle_ttl_ms: 3_600_000,
            admin_id: Some(id.clone()),
            ip: None,
            user_agent: None,
        })
        .await
        .expect("seed session");
    format!("__Host-pos_admin_session={token}")
}

#[tokio::test]
async fn a_viewer_may_read_the_registry_but_not_create() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Viewer, "viewer-token").await;
    let router = registry_app(admin, FakeRegistry::default());

    // `console.data.read` is granted to every role, so a viewer's listing succeeds.
    let listed = router
        .clone()
        .oneshot(get_with_cookie("/admin/tenants", &cookie))
        .await
        .expect("route list");
    assert_eq!(
        listed.status(),
        StatusCode::OK,
        "a viewer may read the registry"
    );

    // Creating a tenant needs `console.orgs.manage`, which a viewer lacks — a 403, distinct from the
    // 401 an unauthenticated caller gets: the viewer is signed in, only under-privileged.
    let denied = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "X" }),
            &cookie,
        ))
        .await
        .expect("route create");
    assert_eq!(
        denied.status(),
        StatusCode::FORBIDDEN,
        "a viewer cannot create a tenant"
    );
}

#[tokio::test]
async fn an_ops_admin_cannot_create_in_the_registry() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Ops, "ops-token").await;
    let router = registry_app(admin, FakeRegistry::default());
    let denied = router
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "X" }),
            &cookie,
        ))
        .await
        .expect("route create");
    assert_eq!(
        denied.status(),
        StatusCode::FORBIDDEN,
        "ops has no tenant/brand creation"
    );
}

#[tokio::test]
async fn an_owner_session_may_create_in_the_registry() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let router = registry_app(admin, FakeRegistry::default());
    let created = router
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo Pizza" }),
            &cookie,
        ))
        .await
        .expect("route create");
    assert_eq!(
        created.status(),
        StatusCode::CREATED,
        "an owner may create a tenant"
    );
}
