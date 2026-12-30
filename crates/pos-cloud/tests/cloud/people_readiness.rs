// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What each role at a store lacks before the store enforces permissions, and turning that on
//! (the ADR-0158 rollout).

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::people::{AssignmentScope, NewRoleTemplate, RoleTemplateId, RoleTemplateStore};
use pos_cloud::registry::EntityStatus;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::StoreId;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;
use tower::ServiceExt;

use crate::people_scopes::{seed_assignment, seed_person};
use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakePeople, FakeRegistry, FakeRollups, FakeSettings,
    FakeWebhooks, NOW_MS, app_all, clock, get_with_cookie, json_body, provisioned_admin,
    role_session_cookie, seed_a_cashier, seed_store, store_id, tenant,
};

/// The readiness read over the people and settings fakes, with the one store these tests read
/// seeded active.
fn readiness_app(admin: FakeAdmin, people: &FakePeople, settings: FakeSettings) -> axum::Router {
    let registry = FakeRegistry::default();
    seed_store(&registry, tenant(), store_id(), true);
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::permissions_readiness_router(
        people.clone(),
        settings,
        registry,
        people.groups(),
        FakeConfigTrees::default(),
        admin,
        clock(),
    ))
}

/// The readiness read's address for `store`.
fn readiness_url(store: StoreId) -> String {
    format!(
        "/admin/stores/{}/permissions/readiness?tenant_id={}",
        store.as_ulid(),
        tenant().as_ulid()
    )
}

/// Seeds the three people the readiness test reads: Alice as a Cashier at the store, Bao with a
/// tenant-wide role granting everything a store decides, and Cam with only a role since archived.
async fn seed_readiness(people: &FakePeople) {
    let (_alice, _cashier) = seed_a_cashier(people, store_id()).await;
    let everything: Vec<String> = pos_core::permission::Permission::ALL
        .iter()
        .map(|permission| permission.meta())
        .filter(|meta| meta.group != pos_core::permission::PermissionGroup::CloudAdministration)
        .map(|meta| meta.id.to_owned())
        .collect();
    let (lead, old) = (
        RoleTemplateId::new(Ulid::from_u128(0x1EAD)),
        RoleTemplateId::new(Ulid::from_u128(0x01D)),
    );
    for (role_template_id, name, permissions) in [(lead, "Lead", everything), (old, "Old", vec![])]
    {
        let new = NewRoleTemplate {
            role_template_id,
            tenant_id: tenant(),
            name: name.to_owned(),
            permissions,
            permissions_with_approval: Vec::new(),
            discount_ceiling_minor: None,
            discount_ceilings: Vec::new(),
        };
        RoleTemplateStore::create(people, &new)
            .await
            .expect("create role");
    }
    people
        .roles
        .rows
        .lock()
        .expect("lock")
        .iter_mut()
        .for_each(|row| {
            if row.record.role_template_id == old {
                row.record.status = EntityStatus::Archived;
            }
        });
    let bao = seed_person(people, 0xB40, "C02", "Bao").await;
    let cam = seed_person(people, 0xCA3, "C03", "Cam").await;
    seed_assignment(people, 2, bao, AssignmentScope::Tenant, lead).await;
    seed_assignment(people, 3, cam, AssignmentScope::Store(store_id()), old).await;
}

/// `permissions.enforced` set on at the store's own scope, by a person.
fn enforced_at_the_store() -> pos_cloud::settings::SettingValue {
    pos_cloud::settings::SettingValue {
        setting_key: "permissions.enforced".to_owned(),
        scope: Open::from_known(pos_proto::settings::SettingScope::Store),
        scope_id: store_id().to_string(),
        value: serde_json::json!(true),
        update_time: Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"),
        pack_country_code: None,
    }
}

/// Before a store enforces each person's own permissions, the console reads what each role held
/// there does not grant (ADR-0158, Rollout). It needs `console.people.read`, as every read of the
/// store's staff does; it names roles and counts people, and names nobody.
#[tokio::test]
async fn the_readiness_read_lists_each_roles_gaps_and_names_nobody() {
    let admin = provisioned_admin();
    let people = FakePeople::default();
    seed_readiness(&people).await;
    let settings = FakeSettings::default();
    let router = readiness_app(admin.clone(), &people, settings.clone());

    for (role, token) in [
        (AdminRole::Viewer, "viewer-ready"),
        (AdminRole::Ops, "ops-ready"),
    ] {
        let cookie = role_session_cookie(&admin, role, token).await;
        let refused = router
            .clone()
            .oneshot(get_with_cookie(&readiness_url(store_id()), &cookie))
            .await
            .expect("route the read");
        assert_eq!(
            refused.status(),
            StatusCode::FORBIDDEN,
            "{role:?} lacks console.people.read"
        );
    }

    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-ready").await;
    let read = router
        .clone()
        .oneshot(get_with_cookie(&readiness_url(store_id()), &owner))
        .await
        .expect("route the read");
    assert_eq!(read.status(), StatusCode::OK);
    let body = json_body(read).await;
    assert_eq!(body["store_id"], store_id().as_ulid().to_string());
    assert_eq!(body["enforced"], false, "the default");
    assert!(body.get("enforced_scope").is_none() && body.get("enforced_scope_id").is_none());
    assert_eq!(
        body["people_without_role"], 1,
        "Cam holds only an archived role"
    );
    let roles = body["roles"].as_array().expect("roles");
    let names: Vec<&str> = roles
        .iter()
        .filter_map(|role| role["name"].as_str())
        .collect();
    assert_eq!(
        names,
        vec!["Cashier", "Lead"],
        "the archived role is not listed"
    );
    assert_eq!(roles[0]["people"], 1);
    assert_eq!(
        roles[0]["missing"][0],
        serde_json::json!({ "id": "sales.item.mark_unavailable", "group": "SALES", "risk": "LOW" }),
        "an everyday permission first, the catalogue's first"
    );
    assert!(
        !roles[0]["missing"]
            .as_array()
            .expect("missing")
            .iter()
            .any(|permission| permission["id"] == "billing.discount.apply"),
        "what the role grants is not missing"
    );
    assert_eq!(roles[1]["people"], 1, "reached through the tenant");
    assert_eq!(roles[1]["missing"], serde_json::json!([]));
    let text = body.to_string();
    for person in ["Alice", "Bao", "Cam", "C01", "C02", "C03"] {
        assert!(!text.contains(person), "no person is named: {text}");
    }

    // The store's own value, and where it comes from.
    pos_cloud::settings::SettingsStore::put(&settings, tenant(), &enforced_at_the_store())
        .await
        .expect("write the value");
    let read = router
        .clone()
        .oneshot(get_with_cookie(&readiness_url(store_id()), &owner))
        .await
        .expect("route the read");
    let body = json_body(read).await;
    assert_eq!(body["enforced"], true);
    assert_eq!(body["enforced_scope"], "SETTING_SCOPE_STORE");
    assert_eq!(body["enforced_scope_id"], store_id().to_string());

    let elsewhere = router
        .oneshot(get_with_cookie(
            &readiness_url(StoreId::new(Ulid::from_u128(0xDEAD))),
            &owner,
        ))
        .await
        .expect("route the read");
    assert_eq!(
        elsewhere.status(),
        StatusCode::NOT_FOUND,
        "a store the tenant does not have"
    );
}

/// The readiness read and the two switch routes over the same people and settings (ADR-0272).
fn switch_app(admin: FakeAdmin, people: &FakePeople, settings: FakeSettings) -> axum::Router {
    let registry = FakeRegistry::default();
    seed_store(&registry, tenant(), store_id(), true);
    let switch = http::permissions_switch_router(
        people.clone(),
        http::SwitchStores {
            settings: pos_cloud_config::package_pin::WithPackages::new(
                settings.clone(),
                pos_cloud_config::packages::InMemoryPackages::new(),
                pos_cloud_config::package_pin::InMemoryReleases::new(),
            ),
            registry: registry.clone(),
            groups: people.groups(),
            config_trees: FakeConfigTrees::default(),
        },
        admin.clone(),
        clock(),
        Arc::new(NoopAuditRecorder),
    );
    readiness_app(admin, people, settings).merge(switch)
}

/// A switch route's address for the store.
fn switch_url(action: &str) -> String {
    format!(
        "/admin/stores/{}/permissions/{action}",
        store_id().as_ulid()
    )
}

/// A store moves to enforcing only once nobody on its roster would be stuck, and only by somebody
/// who manages people; a pause is the recorded way back (ADR-0272 decisions 3, 4 and 6).
#[tokio::test]
async fn a_store_enforces_only_once_ready_and_a_pause_takes_it_back() {
    let admin = provisioned_admin();
    let people = FakePeople::default();
    seed_readiness(&people).await;
    let settings = FakeSettings::default();
    let router = switch_app(admin.clone(), &people, settings.clone());
    let body = serde_json::json!({ "tenant_id": tenant().as_ulid().to_string() });
    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-switch").await;
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-switch").await;

    let read = |router: axum::Router| async {
        json_body(
            router
                .oneshot(get_with_cookie(&readiness_url(store_id()), &owner))
                .await
                .expect("route the read"),
        )
        .await
    };

    // Cam holds only an archived role, so he could do nothing once the store enforces.
    let before = read(router.clone()).await;
    assert_eq!(before["ready"], false);
    assert_eq!(
        before["uncovered"],
        serde_json::json!([]),
        "Bao's role covers every act"
    );
    let refused = router
        .clone()
        .oneshot(crate::post_with_cookie(
            &switch_url("enforce"),
            &body,
            &owner,
        ))
        .await
        .expect("route the enforce");
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert!(
        json_body(refused)
            .await
            .to_string()
            .contains("PERMISSIONS_NOT_READY")
    );
    assert_eq!(
        read(router.clone()).await["enforced"],
        false,
        "nothing was written"
    );

    // Cam is archived: everybody left holds a role, and Bao approves what Alice holds with it.
    people
        .employees
        .rows
        .lock()
        .expect("lock")
        .iter_mut()
        .for_each(|row| {
            if row.code == "C03" {
                row.status = EntityStatus::Archived;
            }
        });
    assert_eq!(read(router.clone()).await["ready"], true);

    let forbidden = router
        .clone()
        .oneshot(crate::post_with_cookie(&switch_url("enforce"), &body, &ops))
        .await
        .expect("route the enforce");
    assert_eq!(
        forbidden.status(),
        StatusCode::FORBIDDEN,
        "Ops lacks console.people.manage"
    );

    let moved = router
        .clone()
        .oneshot(crate::post_with_cookie(
            &switch_url("enforce"),
            &body,
            &owner,
        ))
        .await
        .expect("route the enforce");
    assert_eq!(moved.status(), StatusCode::OK);
    let after = read(router.clone()).await;
    assert_eq!(after["enforced"], true);
    assert_eq!(after["enforced_scope"], "SETTING_SCOPE_STORE");

    let paused = router
        .clone()
        .oneshot(crate::post_with_cookie(&switch_url("pause"), &body, &owner))
        .await
        .expect("route the pause");
    assert_eq!(paused.status(), StatusCode::OK);
    let back = read(router).await;
    assert_eq!(back["enforced"], false);
    assert_eq!(
        back["enforced_scope"], "SETTING_SCOPE_STORE",
        "a recorded pause, not a default"
    );
}

/// The tenant-wide count (ADR-0272): how many active stores do not check each person's permissions
/// yet and how many of those are ready, judged per store as the store read judges it. An archived
/// store is not counted, a store that enforces leaves the count, and nobody is named.
#[tokio::test]
async fn the_tenant_wide_count_says_which_stores_do_not_check_yet_and_which_are_ready() {
    let admin = provisioned_admin();
    let people = FakePeople::default();
    seed_readiness(&people).await;
    let settings = FakeSettings::default();
    let registry = FakeRegistry::default();
    let ready_store = StoreId::new(Ulid::from_u128(0x0ADB));
    let archived_store = StoreId::new(Ulid::from_u128(0x0ADC));
    seed_store(&registry, tenant(), store_id(), true);
    seed_store(&registry, tenant(), ready_store, true);
    seed_store(&registry, tenant(), archived_store, false);
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    let router = http::router(app).merge(http::permissions_readiness_router(
        people.clone(),
        settings.clone(),
        registry,
        people.groups(),
        FakeConfigTrees::default(),
        admin.clone(),
        clock(),
    ));
    let url = format!("/admin/people/readiness?tenant_id={}", tenant().as_ulid());

    let viewer = role_session_cookie(&admin, AdminRole::Viewer, "viewer-count").await;
    let refused = router
        .clone()
        .oneshot(get_with_cookie(&url, &viewer))
        .await
        .expect("route the read");
    assert_eq!(
        refused.status(),
        StatusCode::FORBIDDEN,
        "it needs console.people.read"
    );

    let owner = role_session_cookie(&admin, AdminRole::Owner, "owner-count").await;
    let read = router
        .clone()
        .oneshot(get_with_cookie(&url, &owner))
        .await
        .expect("route the read");
    assert_eq!(read.status(), StatusCode::OK);
    let body = json_body(read).await;
    assert_eq!(body["stores"], 2, "the archived store is not counted");
    assert_eq!(body["not_checking"], 2);
    assert_eq!(
        body["ready"], 1,
        "Cam holds no role at the first store; only Bao's tenant-wide role reaches the second"
    );
    assert_eq!(
        body["not_checking_stores"],
        serde_json::json!([
            { "store_id": store_id().as_ulid().to_string(), "ready": false },
            { "store_id": ready_store.as_ulid().to_string(), "ready": true },
        ])
    );
    let text = body.to_string();
    for person in ["Alice", "Bao", "Cam", "C01", "C02", "C03"] {
        assert!(!text.contains(person), "no person is named: {text}");
    }

    pos_cloud::settings::SettingsStore::put(&settings, tenant(), &enforced_at_the_store())
        .await
        .expect("write the value");
    let body = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(&url, &owner))
            .await
            .expect("route the read"),
    )
    .await;
    assert_eq!(
        body["not_checking"], 1,
        "the enforcing store leaves the count"
    );
    assert_eq!(body["ready"], 1);

    let malformed = router
        .oneshot(get_with_cookie(
            "/admin/people/readiness?tenant_id=nope",
            &owner,
        ))
        .await
        .expect("route the read");
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
}
