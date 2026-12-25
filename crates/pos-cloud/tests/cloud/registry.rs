// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The org registry (ADR-0065): its audit trail, the roles a new tenant starts with, and tenants and
//! stores created and renamed by name.

use core::future::Future;
use core::pin::Pin;
use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::{AuditRecorder, AuditSink, AuditStore, NoopAuditRecorder};
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::people::{
    NewRoleTemplate, RoleTemplate, RoleTemplateId, RoleTemplateStore, RoleTemplateUpdate,
};
use pos_cloud::registry::{EntityStatus, RegistryStore, TenantRecord};
use pos_cloud::starting_roles::{
    AREA_PRESETS, preset_name, seed_starting_roles, starting_role_grants, starting_role_name,
};
use pos_cloud::starting_settings::{NewStoreValues, StartingSettings, StartingSettingsUnavailable};
use pos_cloud::version::Versioned;
use pos_core::permission::Role;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeAudit, FakeConfigTrees, FakePeople, FakeRegistry, admin_cookie, create_tenant, get,
    get_with_cookie, json_body, patch_with_etag, post_with_cookie, provisioned_admin, registry_app,
    registry_app_over, registry_app_over_people, registry_app_with_audit,
};

#[tokio::test]
async fn registry_is_behind_the_session_guard() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    // No session cookie → the guard denies before any listing is revealed.
    let denied = router
        .oneshot(get("/admin/tenants", None))
        .await
        .expect("route unauthenticated");
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn registry_writes_record_to_the_audit_trail() {
    let audit = FakeAudit::default();
    let sink: Arc<dyn AuditRecorder> = Arc::new(AuditSink::new(audit.clone()));
    let router = registry_app_with_audit(provisioned_admin(), FakeRegistry::default(), sink);
    let cookie = admin_cookie(&router).await;

    // A tenant create mints its id server-side and, on success, records one audit entry.
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo Pizza" }),
            &cookie,
        ))
        .await
        .expect("route create tenant");
    assert_eq!(created.status(), StatusCode::CREATED);
    let tenant_id = json_body(created).await["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    // A store create under it records a second entry, scoped to the tenant.
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/stores",
            &serde_json::json!({ "tenant_id": tenant_id, "name": "Bến Thành" }),
            &cookie,
        ))
        .await
        .expect("route create store");
    assert_eq!(created.status(), StatusCode::CREATED);
    let store_id = json_body(created).await["store_id"]
        .as_str()
        .expect("a store id")
        .to_owned();

    let recorded = audit.list(None, 10).await.expect("list audit entries");
    assert_eq!(
        recorded.len(),
        4,
        "each successful write records one entry, a new tenant's starting roles one more, and a \
         new store's new-store values one more"
    );
    let store_entry = recorded
        .iter()
        .find(|entry| entry.action == "store.create")
        .expect("the store create was recorded");
    assert_eq!(store_entry.entity_type, "store");
    assert_eq!(
        store_entry.entity_id, store_id,
        "the new entity's id is recorded"
    );
    assert_eq!(
        store_entry.tenant_id.map(|id| id.to_string()),
        Some(tenant_id.clone()),
        "the entry is scoped to the owning tenant"
    );
    assert!(store_entry.before.is_none(), "a create has no prior value");
    assert!(
        store_entry.after.is_some(),
        "a create records the new value"
    );
    assert!(
        !store_entry.actor.email.is_empty() && !store_entry.actor.admin_id.is_empty(),
        "the acting admin is snapshotted onto the entry"
    );
    assert!(
        recorded.iter().any(|entry| entry.action == "tenant.create"),
        "the tenant create was recorded too"
    );
}

/// The roles a people store holds for a tenant.
async fn roles_of(people: &FakePeople, tenant: TenantId) -> Vec<Versioned<RoleTemplate>> {
    RoleTemplateStore::list(people, tenant)
        .await
        .expect("list roles")
}

/// A tenant the console creates starts with six roles, one for each of `pos-core`'s built-in roles,
/// named in the language it was created in and granting what the catalogue's defaults say
/// ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)): a default
/// role holds a permission directly, and every other role holds a PIN-flagged one with approval.
/// The seeding is audited by ids and counts, never a name.
#[tokio::test]
async fn a_new_tenant_starts_with_six_roles_granting_the_catalogue_defaults() {
    let audit = FakeAudit::default();
    let people = FakePeople::default();
    let router = registry_app_over_people(
        provisioned_admin(),
        FakeRegistry::default(),
        people.clone(),
        Arc::new(AuditSink::new(audit.clone())),
    );
    let cookie = admin_cookie(&router).await;
    let body = serde_json::json!({ "name": "Demo Pizza", "language": "vi" });
    let tenant_id = create_tenant(&router, &cookie, &body).await;

    let roles = roles_of(&people, tenant_id).await;
    assert_eq!(
        roles.len(),
        Role::ALL.len() + AREA_PRESETS.len(),
        "one role per built-in role, and the country and branch managers (ADR-0294)"
    );
    for (_, role, key) in AREA_PRESETS {
        let name = preset_name(key, Some("vi")).expect("named in Vietnamese");
        let seeded = roles
            .iter()
            .find(|seeded| seeded.record.name == name)
            .unwrap_or_else(|| panic!("{key} is seeded as {name}"));
        assert_eq!(
            seeded.record.permissions,
            starting_role_grants(role).0,
            "{key}"
        );
    }
    for role in Role::ALL {
        let name = starting_role_name(*role, Some("vi"));
        let seeded = roles
            .iter()
            .find(|seeded| seeded.record.name == name)
            .unwrap_or_else(|| panic!("{role:?} is seeded as {name}"));
        let (directly, with_approval) = starting_role_grants(*role);
        assert_eq!(seeded.record.permissions, directly, "{role:?} directly");
        assert_eq!(
            seeded.record.permissions_with_approval, with_approval,
            "{role:?} with approval"
        );
        assert_eq!(seeded.record.discount_ceiling_minor, None);
        assert_eq!(seeded.record.status, EntityStatus::Active);
    }
    let cook = starting_role_name(Role::Cook, Some("vi"));
    let cook = roles
        .iter()
        .find(|seeded| seeded.record.name == cook)
        .expect("the cook");
    assert_eq!(
        cook.record.permissions_with_approval,
        vec!["sales.line.void_fired".to_owned()],
        "a cook holds with approval only the PIN-flagged acts of the groups it works in (ADR-0268)"
    );

    let recorded = audit.list(None, 10).await.expect("list audit entries");
    let seed = recorded
        .iter()
        .find(|entry| entry.action == "role.seed")
        .expect("the seeding is audited");
    let after = seed.after.as_ref().expect("an after");
    assert_eq!(after["created"], 8);
    assert_eq!(after["kept"], 0);
    assert_eq!(after["role_template_ids"].as_array().map(Vec::len), Some(8));
    assert_eq!(seed.entity_id, tenant_id.to_string());
    let trail = serde_json::to_string(after).expect("serialise");
    assert!(
        !trail.contains(&cook.record.name),
        "ids and counts, never a name: {trail}"
    );
}

/// Seeding a tenant again writes nothing: each starting role's id is derived from the tenant's,
/// so the six are found, and a role the owner has since renamed keeps its new name (ADR-0158).
#[tokio::test]
async fn seeding_a_tenant_again_writes_nothing_and_keeps_a_rename() {
    let people = FakePeople::default();
    let router = registry_app_over_people(
        provisioned_admin(),
        FakeRegistry::default(),
        people.clone(),
        Arc::new(NoopAuditRecorder),
    );
    let cookie = admin_cookie(&router).await;
    let body = serde_json::json!({ "name": "Demo Pizza", "language": "vi" });
    let tenant_id = create_tenant(&router, &cookie, &body).await;

    let cashier_name = starting_role_name(Role::Cashier, Some("vi"));
    let roles = roles_of(&people, tenant_id).await;
    let cashier = roles
        .iter()
        .find(|seeded| seeded.record.name == cashier_name)
        .expect("the cashier");
    let rename = RoleTemplateUpdate {
        role_template_id: cashier.record.role_template_id,
        tenant_id,
        name: "Front of house".to_owned(),
        permissions: cashier.record.permissions.clone(),
        permissions_with_approval: cashier.record.permissions_with_approval.clone(),
        discount_ceiling_minor: None,
        discount_ceilings: None,
        status: EntityStatus::Active,
    };
    RoleTemplateStore::update(&people, &rename, &cashier.etag)
        .await
        .expect("rename");

    let again = seed_starting_roles(&people, tenant_id, Some("vi"))
        .await
        .expect("seed again");
    assert!(again.created.is_empty(), "nothing is written twice");
    assert_eq!(again.kept.len(), 8);
    let after = roles_of(&people, tenant_id).await;
    assert_eq!(after.len(), 8);
    assert!(
        after
            .iter()
            .any(|seeded| seeded.record.name == "Front of house"),
        "the rename stands"
    );
}

/// Without a language, or with one the console's packs do not carry, the starting roles are named
/// in English; and a tenant created later leaves an earlier one's roles alone (ADR-0158).
#[tokio::test]
async fn a_tenant_created_without_a_language_names_its_roles_in_english() {
    let people = FakePeople::default();
    let router = registry_app_over_people(
        provisioned_admin(),
        FakeRegistry::default(),
        people.clone(),
        Arc::new(NoopAuditRecorder),
    );
    let cookie = admin_cookie(&router).await;
    let first = serde_json::json!({ "name": "Demo Pizza", "language": "vi" });
    let first = create_tenant(&router, &cookie, &first).await;

    for body in [
        serde_json::json!({ "name": "Demo Pizza Japan" }),
        serde_json::json!({ "name": "Demo Pizza India", "language": "hi" }),
    ] {
        let tenant_id = create_tenant(&router, &cookie, &body).await;
        let names: Vec<String> = roles_of(&people, tenant_id)
            .await
            .into_iter()
            .map(|seeded| seeded.record.name)
            .collect();
        for role in Role::ALL {
            assert!(
                names.contains(&starting_role_name(*role, None)),
                "{body}: {names:?}"
            );
        }
    }
    assert_eq!(
        roles_of(&people, first).await.len(),
        8,
        "the first tenant is untouched by the others"
    );
}

#[tokio::test]
async fn registry_creates_and_lists_named_tenant_and_store_without_typing_a_ulid() {
    let router = registry_app(provisioned_admin(), FakeRegistry::default());
    let cookie = admin_cookie(&router).await;

    // Create a tenant by name; the id is minted server-side and returned once.
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo Pizza" }),
            &cookie,
        ))
        .await
        .expect("route create tenant");
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json_body(created).await;
    assert_eq!(created["name"], "Demo Pizza");
    assert_eq!(created["status"], "active");
    let tenant_id = created["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();

    // It shows in the listing the picker reads.
    let listed = router
        .clone()
        .oneshot(get_with_cookie("/admin/tenants", &cookie))
        .await
        .expect("route list tenants");
    assert_eq!(listed.status(), StatusCode::OK);
    let tenants = json_body(listed).await;
    assert_eq!(tenants.as_array().expect("array").len(), 1);
    assert_eq!(tenants[0]["tenant_id"], tenant_id);

    // Create a store under it — again, no ULID typed by the operator.
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/stores",
            &serde_json::json!({ "tenant_id": tenant_id, "name": "Bến Thành" }),
            &cookie,
        ))
        .await
        .expect("route create store");
    assert_eq!(created.status(), StatusCode::CREATED);
    let store = json_body(created).await;
    assert_eq!(store["name"], "Bến Thành");
    assert_eq!(store["brand_id"], serde_json::Value::Null);
    let store_id = store["store_id"].as_str().expect("a store id").to_owned();

    // And it lists for its tenant.
    let listed = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/stores?tenant_id={tenant_id}"),
            &cookie,
        ))
        .await
        .expect("route list stores");
    let stores = json_body(listed).await;
    assert_eq!(stores.as_array().expect("array").len(), 1);
    assert_eq!(stores[0]["store_id"], store_id);
}

#[tokio::test]
async fn registry_renames_a_tenant_and_404s_an_unknown_one() {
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
    // A create hands back the version it starts at, so an edit needs no second round trip
    // (ADR-0094).
    let etag = created_body["etag"].as_str().expect("an etag").to_owned();

    // Rename it, naming the version being replaced.
    let renamed = router
        .clone()
        .oneshot(patch_with_etag(
            &format!("/admin/tenants/{tenant_id}"),
            &serde_json::json!({ "name": "Demo Pizza", "status": "active" }),
            &cookie,
            &etag,
        ))
        .await
        .expect("route rename");
    assert_eq!(renamed.status(), StatusCode::OK);
    let renamed_body = json_body(renamed).await;
    assert_eq!(renamed_body["name"], "Demo Pizza");
    let next_etag = renamed_body["etag"].as_str().expect("a new etag");
    assert_ne!(
        next_etag, etag,
        "an applied update moves the version, or the next write would be unguarded"
    );

    // Renaming an unknown tenant is a 404, not a silent success.
    let missing = router
        .clone()
        .oneshot(patch_with_etag(
            &format!("/admin/tenants/{}", Ulid::from_u128(9_999)),
            &serde_json::json!({ "name": "Nope", "status": "active" }),
            &cookie,
            &etag,
        ))
        .await
        .expect("route rename missing");
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

/// A tenant written straight to the registry, as one created before the starting roles was, with
/// one hand-made role whose name is the cashier preset's, spelt with other spaces and case. Answers
/// the tenant and the preset's name.
async fn older_tenant_with_a_cashier(
    registry: &FakeRegistry,
    people: &FakePeople,
) -> (TenantId, String) {
    let tenant_id = TenantId::new(Ulid::from_u128(0x0190_0000_0000_0000_0000_0000_0000_0A00));
    RegistryStore::create_tenant(
        registry,
        &TenantRecord {
            tenant_id,
            name: "Demo Pizza (giả)".to_owned(),
            status: EntityStatus::Active,
        },
    )
    .await
    .expect("create the tenant");
    let cashier = starting_role_name(Role::Cashier, Some("vi"));
    RoleTemplateStore::create(
        people,
        &NewRoleTemplate {
            role_template_id: RoleTemplateId::new(Ulid::from_u128(
                0x0190_0000_0000_0000_0000_0000_0000_0B01,
            )),
            tenant_id,
            name: format!(" {} ", cashier.to_uppercase()),
            permissions: vec!["sales.line.add".to_owned()],
            permissions_with_approval: Vec::new(),
            discount_ceiling_minor: None,
            discount_ceilings: Vec::new(),
        },
    )
    .await
    .expect("the hand-made role");

    (tenant_id, cashier)
}

/// A tenant older than the starting roles gets the presets it lacks from `POST /admin/role-presets`
/// ([ADR-0266](../../../../docs/adr/0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md)
/// decision 3): a name a role already has is skipped, nothing is written twice, and the write is
/// audited by ids and counts.
#[tokio::test]
async fn an_older_tenant_adds_the_role_presets_it_lacks_once() {
    let people = FakePeople::default();
    let registry = FakeRegistry::default();
    let audit = FakeAudit::default();
    let sink: Arc<dyn AuditRecorder> = Arc::new(AuditSink::new(audit.clone()));
    let router =
        registry_app_over_people(provisioned_admin(), registry.clone(), people.clone(), sink);
    let cookie = admin_cookie(&router).await;

    let (tenant_id, cashier) = older_tenant_with_a_cashier(&registry, &people).await;

    let body = serde_json::json!({ "tenant_id": tenant_id.to_string(), "language": "vi" });
    let first = router
        .clone()
        .oneshot(post_with_cookie("/admin/role-presets", &body, &cookie))
        .await
        .expect("route role presets");
    assert_eq!(first.status(), StatusCode::OK);
    let first = json_body(first).await;
    assert_eq!(first["created"].as_array().map(Vec::len), Some(7));
    assert_eq!(first["kept"].as_array().map(Vec::len), Some(0));
    assert_eq!(first["skipped"], serde_json::json!([cashier]));
    let names: Vec<String> = roles_of(&people, tenant_id)
        .await
        .into_iter()
        .map(|role| role.record.name)
        .collect();
    assert_eq!(
        names.len(),
        8,
        "seven presets beside the hand-made role: {names:?}"
    );
    for role in [
        Role::Owner,
        Role::Manager,
        Role::Supervisor,
        Role::Server,
        Role::Cook,
    ] {
        assert!(
            names.contains(&starting_role_name(role, Some("vi"))),
            "{role:?}: {names:?}"
        );
    }

    let again = router
        .clone()
        .oneshot(post_with_cookie("/admin/role-presets", &body, &cookie))
        .await
        .expect("route role presets again");
    assert_eq!(again.status(), StatusCode::OK);
    let again = json_body(again).await;
    assert_eq!(
        again["created"],
        serde_json::json!([]),
        "nothing is written twice"
    );
    assert_eq!(again["kept"].as_array().map(Vec::len), Some(7));
    assert_eq!(roles_of(&people, tenant_id).await.len(), 8);

    let seeds: Vec<_> = audit
        .list(None, 10)
        .await
        .expect("list audit entries")
        .into_iter()
        .filter(|entry| entry.action == "role.seed")
        .collect();
    assert_eq!(seeds.len(), 1, "only the call that wrote is audited");
    let trail = serde_json::to_string(&seeds[0].after).expect("serialise");
    assert!(
        !trail.contains(&cashier),
        "ids and counts, never a name: {trail}"
    );

    let unknown = serde_json::json!({ "tenant_id": Ulid::from_u128(7).to_string() });
    let refused = router
        .clone()
        .oneshot(post_with_cookie("/admin/role-presets", &unknown, &cookie))
        .await
        .expect("route role presets for nobody");
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
}

/// A new store's id and the body its create answered, created over `router` under `tenant_id`.
async fn create_store(
    router: &axum::Router,
    cookie: &str,
    tenant_id: TenantId,
) -> (StoreId, serde_json::Value) {
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/stores",
            &serde_json::json!({ "tenant_id": tenant_id.to_string(), "name": "Thảo Điền" }),
            cookie,
        ))
        .await
        .expect("route create store");
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = json_body(created).await;
    let store_id = body["store_id"].as_str().expect("a store id");
    (
        StoreId::new(store_id.parse::<Ulid>().expect("a ULID")),
        body,
    )
}

#[tokio::test]
async fn a_store_created_through_the_api_checks_each_persons_permissions_from_the_start() {
    // ADR-0266 decision 1: a new store enforces. Before, only the console's wizard gave the
    // new-store values (a second call), so a store a script or a partner created ran unenforced.
    let registry = FakeRegistry::default();
    let config_trees = FakeConfigTrees::default();
    let starting_settings = crate::starting_settings_over(&registry, &config_trees);
    let router = registry_app_over(
        provisioned_admin(),
        registry,
        FakePeople::default(),
        config_trees.clone(),
        Arc::new(NoopAuditRecorder),
        starting_settings,
    );
    let cookie = admin_cookie(&router).await;
    let tenant_id = create_tenant(
        &router,
        &cookie,
        &serde_json::json!({ "name": "Demo Pizza" }),
    )
    .await;

    let (store_id, body) = create_store(&router, &cookie, tenant_id).await;

    let given = &body["new_store_values"];
    assert_eq!(given["published"], serde_json::json!(true));
    assert!(
        given["applied"]
            .as_array()
            .expect("the settings written")
            .contains(&serde_json::json!("permissions.enforced")),
        "the answer names what the store was given, for the console's wizard to show: {given}"
    );
    let tree = config_trees
        .load(tenant_id, store_id)
        .await
        .expect("load")
        .expect("the new store has a published configuration");
    let tenant_layer = &tree.record.layers[0];
    assert_eq!(
        tenant_layer.get("permissions"),
        Some(&serde_json::json!({ "enforced": true })),
        "a new store decides with each person's own permissions from its first day"
    );
    assert_eq!(
        tenant_layer.get("session"),
        Some(&serde_json::json!({ "idle_lock_seconds": 120 })),
        "and takes the rest of the new-store values with it"
    );
}

/// A [`StartingSettings`] whose stores are unreachable.
struct UnreachableSettings;

impl StartingSettings for UnreachableSettings {
    fn give<'a>(
        &'a self,
        _tenant: TenantId,
        _store: StoreId,
    ) -> Pin<
        Box<dyn Future<Output = Result<NewStoreValues, StartingSettingsUnavailable>> + Send + 'a>,
    > {
        Box::pin(async { Err(StartingSettingsUnavailable) })
    }
}

#[tokio::test]
async fn a_store_is_still_created_when_its_new_store_values_cannot_be_written() {
    // The store row is already written: answering an error would invite a retry that creates a
    // second store. `POST /admin/settings/presets` gives the values later.
    let registry = FakeRegistry::default();
    let router = registry_app_over(
        provisioned_admin(),
        registry.clone(),
        FakePeople::default(),
        FakeConfigTrees::default(),
        Arc::new(NoopAuditRecorder),
        Arc::new(UnreachableSettings),
    );
    let cookie = admin_cookie(&router).await;
    let tenant_id = create_tenant(
        &router,
        &cookie,
        &serde_json::json!({ "name": "Demo Pizza" }),
    )
    .await;

    let (store_id, body) = create_store(&router, &cookie, tenant_id).await;

    assert_eq!(
        body.get("new_store_values"),
        None,
        "the console calls the presets itself when the answer does not say they were given"
    );
    let stores = registry.list_stores(tenant_id).await.expect("list stores");
    assert_eq!(stores.len(), 1);
    assert_eq!(stores[0].record.store_id, store_id);
}

/// The standard role set reads as the ten ADR-0294 lists, each with what it is built on and what it
/// grants, from the two catalogues.
#[tokio::test]
async fn the_standard_roles_list_the_ten_with_their_scopes_and_grants() {
    let router = registry_app_over_people(
        provisioned_admin(),
        FakeRegistry::default(),
        FakePeople::default(),
        Arc::new(AuditSink::new(FakeAudit::default())),
    );
    let cookie = admin_cookie(&router).await;
    let listed = router
        .oneshot(get_with_cookie("/admin/standard-roles", &cookie))
        .await
        .expect("route standard roles");
    assert_eq!(listed.status(), StatusCode::OK);
    let listed = json_body(listed).await;
    let roles = listed.as_array().expect("a list");
    assert_eq!(roles.len(), 10);
    let branch = roles
        .iter()
        .find(|role| role["token"] == "STANDARD_ROLE_BRANCH_MANAGER")
        .expect("the branch manager");
    assert_eq!(branch["default_scope"], "GRANT_SCOPE_STORE_GROUP");
    assert_eq!(branch["console_role"], "ops");
    assert_eq!(branch["preset_key"], "branch_manager");
    assert_eq!(
        branch["store_permissions"],
        serde_json::json!(starting_role_grants(Role::Manager).0)
    );
    let cashier = roles
        .iter()
        .find(|role| role["token"] == "STANDARD_ROLE_STORE_CASHIER")
        .expect("the cashier");
    assert!(cashier.get("console_role").is_none(), "{cashier}");
    assert_eq!(cashier["console_permissions"], serde_json::json!([]));
}
