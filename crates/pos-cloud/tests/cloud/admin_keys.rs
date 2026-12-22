//! `GET /admin/keys` (ADR-0280): the Owner sees the deployment's keys by fingerprint, never a value,
//! and no other role sees them.

use axum::http::StatusCode;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::http::key_status_router;
use pos_cloud::keys::inventory::status;
use tower::ServiceExt;

use crate::{clock, get, get_with_cookie, json_body, provisioned_admin, role_session_cookie};

const CLOUD_TOML: &str = "table_token_secret = \"throwaway-keys-screen-value\"\n";

#[tokio::test]
async fn the_owner_sees_fingerprints_and_never_a_value() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "owner-keys-token").await;
    let keys = status(CLOUD_TOML).expect("valid toml");
    let response = key_status_router(admin, clock(), keys, None)
        .oneshot(get_with_cookie("/admin/keys", &cookie))
        .await
        .expect("route the keys read");
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    let rendered = body.to_string();
    assert!(
        !rendered.contains("throwaway-keys-screen-value"),
        "{rendered}"
    );
    let table_token = body["keys"]
        .as_array()
        .and_then(|keys| keys.iter().find(|key| key["register_id"] == "K8"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(table_token["name"], "table_token_secret");
    assert_eq!(table_token["kept_in"], "KEY_KEPT_IN_BUNDLE");
    assert_eq!(
        table_token["rotation_command"],
        "pos-cloud keys rotate table-token"
    );
    assert_eq!(table_token["fingerprint"].as_str().map(str::len), Some(19));
    let unset = body["keys"]
        .as_array()
        .and_then(|keys| keys.iter().find(|key| key["register_id"] == "K9"))
        .cloned()
        .unwrap_or_default();
    assert!(unset["fingerprint"].is_null(), "{unset}");
    // K21, the store-LAN root (ADR-0281), is listed after the file's keys; with no CA it has none.
    let root = body["keys"]
        .as_array()
        .and_then(|keys| keys.last())
        .cloned()
        .unwrap_or_default();
    assert_eq!(root["register_id"], "K21");
    assert_eq!(root["name"], "store_lan_root");
    assert!(root["fingerprint"].is_null(), "{root}");
}

#[tokio::test]
async fn an_admin_is_refused_and_no_session_is_unauthorised() {
    for role in [AdminRole::Admin, AdminRole::Ops, AdminRole::Viewer] {
        let admin = provisioned_admin();
        let cookie = role_session_cookie(&admin, role, "not-owner-keys-token").await;
        let response = key_status_router(admin, clock(), status(CLOUD_TOML).expect("toml"), None)
            .oneshot(get_with_cookie("/admin/keys", &cookie))
            .await
            .expect("route the keys read");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{role:?}");
    }
    let response = key_status_router(provisioned_admin(), clock(), Vec::new(), None)
        .oneshot(get("/admin/keys", None))
        .await
        .expect("route the keys read");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
