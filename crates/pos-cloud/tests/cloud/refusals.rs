// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a refusal says: the AIP-193 envelope (ADR-0026 §27), the field it names on `/admin`, and
//! what it never tells.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::activation::hash_code;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::{Cloud, http};
use pos_core::activation::ActivationCode;
use pos_fakes::FakeStore;
use pos_proto::ids::{DeviceId, StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    FakeActivations, FakeAdmin, FakeCatalog, FakeConfigTrees, FakeKeys, FakePeople, FakeRegistry,
    FakeRollups, FakeWebhooks, admin_cookie, app_all, body_bytes, catalog_app, clock,
    get_with_cookie, json_body, login_rate_limited_router, patch_with_cookie, patch_with_etag,
    people_app_with_audit, post_json, post_with_cookie, provisioned_admin, put_with_cookie,
    registry_app, role_session_cookie, store_id, tenant, ulid_text,
};

/// A refusal answers the envelope — and two different refusals still answer *identically*.
///
/// The second assertion is the one worth having. `activation_refused` collapses a spent, revoked,
/// unknown and raced code into one response on purpose ([ADR-0050](../../../docs/adr/0050-activation-code-exchange.md)),
/// so a prober learns nothing from trying. Giving that refusal a *richer* body is exactly the change
/// that could have reintroduced the oracle it was built to close, so this compares the two bodies
/// byte for byte rather than trusting that they are still the same.
#[tokio::test]
async fn a_refused_activation_answers_the_envelope_and_still_gives_no_oracle() {
    let spent = ActivationCode::from_entropy([31; pos_core::activation::PAYLOAD_LEN]);
    let device = DeviceId::new(Ulid::from_u128(0x00C0_FFEE));
    let activations = FakeActivations::with_issued(hash_code(&spent), tenant(), store_id(), device);
    let router = http::activation_router(
        activations,
        FakeAdmin::default(),
        clock(),
        Arc::new(NoopAuditRecorder),
    );
    let refuse = |code: String| {
        let router = router.clone();
        async move {
            router
                .oneshot(post_json("/activate", &serde_json::json!({ "code": code })))
                .await
                .expect("route the exchange")
        }
    };

    // Spend the code, then present it again: the refusal path.
    let minted = refuse(spent.as_str().to_owned()).await;
    assert_eq!(
        minted.status(),
        StatusCode::CREATED,
        "the code is spent here"
    );
    let replayed = refuse(spent.as_str().to_owned()).await;
    assert_eq!(replayed.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        replayed
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/json"),
        "the refusal is the envelope, not plain text"
    );
    let replayed_bytes = body_bytes(replayed).await;
    let body: serde_json::Value =
        serde_json::from_slice(&replayed_bytes).expect("the refusal parses as the envelope");
    assert_eq!(body["error"]["code"], 403);
    assert_eq!(body["error"]["status"], "PERMISSION_DENIED");
    assert_eq!(body["error"]["message"], "activation refused");
    assert!(
        body["error"].get("details").is_none(),
        "a deliberately generic refusal names no field: {body}"
    );

    // A well-formed code that was never issued must be indistinguishable from the spent one.
    let unknown = ActivationCode::from_entropy([200; pos_core::activation::PAYLOAD_LEN]);
    let missed = refuse(unknown.as_str().to_owned()).await;
    assert_eq!(missed.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        body_bytes(missed).await,
        replayed_bytes,
        "an unknown code and a spent one must answer byte-for-byte alike, or the body is an oracle"
    );
}

/// A throttled login answers the envelope *and* keeps its `Retry-After`.
///
/// The header is the half the body cannot carry: `RESOURCE_EXHAUSTED` says a limit was reached,
/// only `Retry-After` says when to come back. Rebuilding the response around the JSON body is
/// precisely where a header gets dropped, so it is asserted here rather than assumed.
#[tokio::test]
async fn a_rate_limited_login_answers_the_envelope_and_keeps_its_retry_after() {
    let router = login_rate_limited_router(1, 60);
    let bogus = serde_json::json!({ "password": "wrong-passphrase", "totp_code": "000000" });
    let attempt = || {
        let router = router.clone();
        let bogus = bogus.clone();
        async move {
            router
                .oneshot(post_json("/admin/login", &bogus))
                .await
                .expect("route login")
        }
    };
    assert_eq!(
        attempt().await.status(),
        StatusCode::UNAUTHORIZED,
        "the first attempt is inside the limit"
    );

    let throttled = attempt().await;
    assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        throttled.headers().get("retry-after").is_some(),
        "the envelope must not have cost the client its Retry-After"
    );
    let body = json_body(throttled).await;
    assert_eq!(body["error"]["code"], 429);
    assert_eq!(body["error"]["status"], "RESOURCE_EXHAUSTED");
}

/// Clearing an optional id reference means "unset", on every field that has one.
///
/// `brand_id` on a store and `parent_menu_id` on a menu were the two fields whose parse skipped the
/// trim and the empty filter, so an empty string was a `400` for them and "unset" for the other five
/// optional-ULID fields on the same surface (#280). The console only avoided the refusal because
/// every call site mapped `""` to `null` first; nothing on the server said it had to. Both routes
/// are exercised here because the unit test on `parse_optional_ulid` cannot see a handler that stops
/// calling it.
#[tokio::test]
async fn an_empty_optional_id_means_unset_on_the_routes_that_disagreed() {
    let tenant = ulid_text(1);

    // `parent_menu_id: ""` — a top-level menu, not a malformed request.
    let catalog = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&catalog).await;
    let created = catalog
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/menus",
            &serde_json::json!({ "tenant_id": tenant, "name": "Standard", "parent_menu_id": "" }),
            &cookie,
        ))
        .await
        .expect("route create menu");
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(
        json_body(created).await["parent_menu_id"],
        serde_json::Value::Null,
        "a cleared parent is no parent"
    );

    // And a present-but-malformed value is still the caller's error, naming the field.
    let refused = catalog
        .oneshot(post_with_cookie(
            "/admin/catalog/menus",
            &serde_json::json!({ "tenant_id": tenant, "name": "Broken", "parent_menu_id": "nope" }),
            &cookie,
        ))
        .await
        .expect("route the malformed create");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["details"][0]["field"], "parent_menu_id");

    // `brand_id: ""` — a store with no brand.
    let registry = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&registry).await;
    let created = registry
        .clone()
        .oneshot(post_with_cookie(
            "/admin/stores",
            &serde_json::json!({ "tenant_id": tenant, "name": "Bến Thành", "brand_id": "" }),
            &cookie,
        ))
        .await
        .expect("route create store");
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(
        json_body(created).await["brand_id"],
        serde_json::Value::Null,
        "a cleared brand is no brand"
    );

    let refused = registry
        .oneshot(post_with_cookie(
            "/admin/stores",
            &serde_json::json!({ "tenant_id": tenant, "name": "Broken", "brand_id": "nope" }),
            &cookie,
        ))
        .await
        .expect("route the malformed create");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["details"][0]["field"], "brand_id");
}

//
// Half of the cloud's refusals — 177 sites — were a ULID that would not parse, and every one of
// them was hand-written: 63 phrasings of one sentence, no `details` array for a console to mark the
// offending input with, and about 120 that named *every* field the handler had looked at rather
// than the one that was wrong. `parse_ulid_fields` owns all of them now. These three tests are the
// coverage those refusals never had: the full suite passed both before and after every one of the
// 177 bodies changed shape, which is exactly how they drifted in the first place.

/// A `/admin` request with **one** bad id names that field, with the stable reason beside it.
#[tokio::test]
async fn an_admin_refusal_about_one_id_names_the_field_and_a_stable_reason() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;

    let refused = router
        .oneshot(get_with_cookie(
            "/admin/stores?tenant_id=not-a-ulid",
            &cookie,
        ))
        .await
        .expect("route the listing");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["status"], "INVALID_ARGUMENT", "got {body}");
    assert_eq!(body["error"]["message"], "tenant_id is not a ULID");
    assert_eq!(body["error"]["details"][0]["field"], "tenant_id");
    assert_eq!(body["error"]["details"][0]["reason"], "NOT_A_ULID");
}

/// A request carrying **two** ids, one of them wrong, names only the wrong one.
///
/// This is the defect the helper exists to make unwriteable. `PATCH /admin/stores/{store_id}` parses
/// the path's store id and the body's `tenant_id` together, and used to refuse with
/// `"the store id or tenant_id is not a ULID"` whichever one had failed — so an operator whose
/// tenant id was fine was told to go and check it. The console cannot mark a field from a message
/// like that either.
#[tokio::test]
async fn an_admin_refusal_about_two_ids_names_only_the_one_that_was_wrong() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;
    let good_tenant = TenantId::new(
        "01J0000000000000000000TEN0"
            .parse()
            .expect("a valid test ULID"),
    );

    // A real tenant id in the body, a broken store id in the path.
    let refused = router
        .oneshot(patch_with_cookie(
            "/admin/stores/not-a-ulid",
            &serde_json::json!({
                "tenant_id": good_tenant.as_ulid().to_string(),
                "name": "Bến Thành",
                "status": "active",
            }),
            &cookie,
        ))
        .await
        .expect("route the update");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["message"], "store_id is not a ULID");
    assert_eq!(body["error"]["details"][0]["field"], "store_id");
    assert!(
        body["error"]["details"][1].is_null(),
        "the tenant_id in the body parsed, so it is not named: {body}"
    );
}

/// Both ids wrong names both, and the prose says so in the plural.
#[tokio::test]
async fn an_admin_refusal_about_two_bad_ids_names_both_of_them() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;

    let refused = router
        .oneshot(patch_with_cookie(
            "/admin/stores/still-not-a-ulid",
            &serde_json::json!({
                "tenant_id": "also-not-a-ulid",
                "name": "Bến Thành",
                "status": "active",
            }),
            &cookie,
        ))
        .await
        .expect("route the update");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(
        body["error"]["message"], "store_id and tenant_id are not ULIDs",
        "got {body}"
    );
    assert_eq!(body["error"]["details"][0]["field"], "store_id");
    assert_eq!(body["error"]["details"][1]["field"], "tenant_id");
    assert!(
        body["error"]["details"][2].is_null(),
        "one detail per failed field, no more: {body}"
    );
}

//
// 22 refusals were about a value outside a closed set, and each spelled the set into its own
// sentence — `"status must be active or archived"` alone at eighteen routes. `enum_refusal` builds
// the prose from the set it is handed, and each set now has one home on its own enum with the
// parser derived from it too; `crates/pos-cloud/src/http.rs`'s `closed_set_tests` pins that the
// prose still reads as it did and that every listed token is one the parser accepts. These two
// cover what only HTTP can show: the body a caller receives.

/// A closed-set refusal names the field, carries a stable reason, and lists what is accepted.
#[tokio::test]
async fn a_closed_set_refusal_names_the_field_and_a_stable_reason() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo Pizza" }),
            &cookie,
        ))
        .await
        .expect("route create tenant");
    let tenant_id = json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    let refused = router
        .oneshot(patch_with_cookie(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "retired" }),
            &cookie,
        ))
        .await
        .expect("route the update");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["status"], "INVALID_ARGUMENT", "got {body}");
    assert_eq!(
        body["error"]["message"], "status must be active or archived",
        "generated from EntityStatus::ALL, and unchanged from the hand-written sentence"
    );
    assert_eq!(body["error"]["details"][0]["field"], "status");
    assert_eq!(body["error"]["details"][0]["reason"], "INVALID_ENUM_VALUE");
}

/// ADR-0369 decision 3: a body that still carries the old hours is refused, not half read. The hours
/// are the settings `qr.open_from_minute` and `qr.open_until_minute`.
#[tokio::test]
async fn a_qr_publish_that_carries_the_old_business_hours_is_refused() {
    let admin = provisioned_admin();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    ))
    .merge(http::config_channels_router(
        FakeConfigTrees::default(),
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ));
    let cookie = admin_cookie(&router).await;

    let refused = router
        .oneshot(put_with_cookie(
            "/admin/config/qr",
            &serde_json::json!({
                "tenant_id": tenant().as_ulid().to_string(),
                "store_id": store_id().as_ulid().to_string(),
                "enabled": true,
                "staff_confirmation_required": true,
                "per_table_limit": 5,
                "rate_window_secs": 60,
                "business_hours": { "open_hour": 9, "close_hour": 22 },
            }),
            &cookie,
        ))
        .await
        .expect("route the publish");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(
        body["error"]["details"][0]["field"], "business_hours",
        "the refusal names the field: {body}"
    );
}

/// The two `parse_known_tokens` call sites name the field the request actually carries.
///
/// `http.rs`'s unit tests pin that the helper reports whatever field it is handed and lists the
/// accepted set. They cannot pin that the *call sites* hand it the right name — and that is exactly
/// the failure #150 found five of, where a `details` entry named `tax_rates` on a request whose
/// field is `rates`. A console marking `details.field` would mark an input the caller never sent,
/// which is worse than no detail at all because it is confidently wrong. So the two names go
/// through the real routes.
#[tokio::test]
async fn an_unknown_token_names_the_request_field_it_arrived_in() {
    let admin = provisioned_admin();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    ))
    .merge(http::config_channels_router(
        FakeConfigTrees::default(),
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ));
    let cookie = admin_cookie(&router).await;

    // `PublishChannelsRequest` carries `enabled`; `PublishTenderRequest` carries `accepted`.
    for (uri, field) in [
        ("/admin/config/channels", "enabled"),
        ("/admin/config/tender", "accepted"),
    ] {
        let refused = router
            .clone()
            .oneshot(put_with_cookie(
                uri,
                &serde_json::json!({
                    "tenant_id": tenant().as_ulid().to_string(),
                    "store_id": store_id().as_ulid().to_string(),
                    field: ["NOT_A_REAL_TOKEN"],
                }),
                &cookie,
            ))
            .await
            .expect("route the publish");
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{uri}");
        let body = json_body(refused).await;
        assert_eq!(
            body["error"]["details"][0]["field"], field,
            "{uri} must name the field the body carries: {body}"
        );
        assert_eq!(
            body["error"]["details"][0]["reason"], "INVALID_ENUM_VALUE",
            "{uri}: {body}"
        );
        // And the prose lists the set, so a caller learns what to send instead of guessing.
        let message = body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(
            !message.contains("UNSPECIFIED"),
            "{uri} must not offer the token its own parser refuses: {message}"
        );
    }
}

/// An absence answers in the envelope, and carries **no** `details` array.
///
/// 103 refusals about an absent entity or a down dependency moved onto `not_found` and
/// `service_unavailable` (Q3b slice 4b). Neither takes a field, deliberately: `details` names a
/// field the caller got wrong, and a caller asking after a store that does not exist got its fields
/// right. Naming one would send it to fix an input that was fine. `http.rs`'s `absence_tests` pins
/// the retryable/terminal split between the two; this pins the body.
#[tokio::test]
async fn an_absence_is_enveloped_and_names_no_field() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo Pizza" }),
            &cookie,
        ))
        .await
        .expect("route create tenant");
    let tenant_id = json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    // A well-formed store id that names no store.
    let missing = StoreId::new(
        "01JZZZZZZZZZZZZZZZZZZZZZZZ"
            .parse()
            .expect("a valid test ULID"),
    );
    // A well-formed `If-Match` for a row that does not exist: the answer is that the store is
    // absent (`404`), not that the version is stale (`412`). The two are distinguishable, which is
    // the point of the seam returning three outcomes rather than a bool (ADR-0094).
    let refused = router
        .oneshot(patch_with_etag(
            &format!("/admin/stores/{}", missing.as_ulid()),
            &serde_json::json!({ "tenant_id": tenant_id, "name": "Bến Thành", "status": "active" }),
            &cookie,
            "1",
        ))
        .await
        .expect("route the update");
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    let body = json_body(refused).await;
    assert_eq!(body["error"]["status"], "NOT_FOUND", "got {body}");
    assert_eq!(body["error"]["message"], "no such store");
    assert!(
        body["error"]["details"].is_null(),
        "an absent store is not a bad field: {body}"
    );
}

//
// The last 44 refusals, none of them a repeated family, so this is a conversion rather than a
// helper. Three properties are worth pinning even so, and each is one a future reader could
// reasonably get backwards.

/// An authorisation refusal carries **no** `details`, ever.
///
/// This is the rule every slice of Q3b has held to and the only one that is a security property
/// rather than an ergonomic one: naming the missing permission would tell a caller probing its own
/// reach exactly which grant to go after. The `401`/`403`/credential refusals are the sites where
/// the temptation to be helpful is strongest, so the absence is asserted rather than assumed.
#[tokio::test]
async fn an_authorisation_refusal_names_no_field_and_the_missing_permission() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Viewer, "viewer-token").await;
    let router = registry_app(admin, FakeRegistry::default());

    let refused = router
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo Pizza" }),
            &cookie,
        ))
        .await
        .expect("route create tenant");
    assert_eq!(
        refused.status(),
        StatusCode::FORBIDDEN,
        "a signed-in viewer lacks console.orgs.manage"
    );
    let body = json_body(refused).await;
    assert_eq!(body["error"]["status"], "PERMISSION_DENIED", "got {body}");
    assert_eq!(body["error"]["message"], "insufficient permissions");
    assert!(
        body["error"]["details"].is_null(),
        "a refusal is not about a field: {body}"
    );
    // A signed-in person is told which permission they lack, so the console can say who to ask
    // (ADR-0294 decision 4). A key's scope refusal still names nothing.
    assert_eq!(body["error"]["missing_permission"], "console.orgs.manage");
    assert_eq!(
        body["error"]["missing_permission_label_key"],
        "permission.console.orgs.manage"
    );
}

/// A mutual-exclusion refusal names **every** field of the set — the one case where that is right.
///
/// Every other multi-field refusal in Q3b was narrowed to name only what was wrong. This one is the
/// deliberate exception, and the distinction is worth a test because it looks like the same bug:
/// `/admin/assignments` wants exactly one of `store_id`, `employee_id`, `store_group_id` or
/// `scope_kind`, so when the caller sends none or several, *the set* is the mistake and no field
/// alone is at fault.
#[tokio::test]
async fn a_mutual_exclusion_refusal_names_both_fields_because_the_pair_is_the_mistake() {
    let router = people_app_with_audit(
        provisioned_admin(),
        FakePeople::default(),
        Arc::new(NoopAuditRecorder),
    );
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();

    // Neither filter given, so the handler cannot tell which listing was wanted.
    let refused = router
        .oneshot(get_with_cookie(
            &format!("/admin/assignments?tenant_id={tenant_ulid}"),
            &cookie,
        ))
        .await
        .expect("route the listing");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert_eq!(
        body["error"]["message"],
        "name exactly one of store_id, employee_id, store_group_id or scope_kind",
        "got {body}"
    );
    assert_eq!(body["error"]["details"][0]["field"], "store_id");
    assert_eq!(body["error"]["details"][0]["reason"], "MUTUALLY_EXCLUSIVE");
    assert_eq!(body["error"]["details"][1]["field"], "employee_id");
    assert_eq!(body["error"]["details"][2]["field"], "store_group_id");
    assert_eq!(body["error"]["details"][3]["field"], "scope_kind");
}
