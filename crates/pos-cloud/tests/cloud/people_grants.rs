// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/grants` (ADR-0296): a grant reaches the stores its scope names, a country's by their
//! published locale, it counts beside the assignments, and a revoke takes it away at once.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::people::{
    EmployeeId, EmployeeStore, NewEmployee, NewRoleTemplate, RoleTemplateId, RoleTemplateStore,
};
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeConfigTrees, FakePeople, FakeRegistry, admin_cookie, applied, delete_with_cookie,
    get_with_cookie, json_body, people_app, post_with_cookie, provisioned_admin, publish_report,
    put_with_cookie, seed_a_cashier, seed_store, staff_at, store_id, tenant,
};

fn shop(n: u128) -> StoreId {
    StoreId::new(Ulid::from_u128(0x6000 + n))
}

/// Bao, with no assignment, and a Manager role.
async fn seed_bao_and_manager(people: &FakePeople) -> (EmployeeId, RoleTemplateId) {
    let bao = EmployeeId::new(Ulid::from_u128(0xB40));
    EmployeeStore::create(
        people,
        &NewEmployee {
            employee_id: bao,
            tenant_id: tenant(),
            code: "C02".to_owned(),
            name: "Bao".to_owned(),
        },
    )
    .await
    .expect("create employee");
    let manager = RoleTemplateId::new(Ulid::from_u128(0x3A4));
    RoleTemplateStore::create(
        people,
        &NewRoleTemplate {
            role_template_id: manager,
            tenant_id: tenant(),
            name: "Manager".to_owned(),
            permissions: vec!["sales.order.void".to_owned()],
            permissions_with_approval: Vec::new(),
            discount_ceiling_minor: Some(50_000),
            discount_ceilings: Vec::new(),
        },
    )
    .await
    .expect("create role");
    (bao, manager)
}

fn grant_body(
    employee: EmployeeId,
    role: RoleTemplateId,
    scope_kind: &str,
    scope_id: Option<&str>,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "employee_id": employee.as_ulid().to_string(),
        "role_template_id": role.as_ulid().to_string(),
        "scope_kind": scope_kind,
    });
    if let Some(id) = scope_id {
        body["scope_id"] = serde_json::Value::from(id);
    }
    body
}

async fn post_grant(
    router: &axum::Router,
    cookie: &str,
    body: &serde_json::Value,
) -> axum::response::Response {
    router
        .clone()
        .oneshot(post_with_cookie("/admin/grants", body, cookie))
        .await
        .expect("route the grant")
}

/// What the store's node gives a staff code: (permissions, ceiling); `None` when not listed.
async fn held_at(
    config: &FakeConfigTrees,
    store: StoreId,
    code: &str,
) -> Option<(Vec<String>, Option<i64>)> {
    staff_at(config, store)
        .await
        .into_iter()
        .find(|member| member["code"] == code)
        .map(|member| {
            let permissions = member["permissions"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            (permissions, member["discount_ceiling_minor"].as_i64())
        })
}

/// Two stores: ours publishes Vietnam, shop 1 Japan.
fn two_countries() -> (FakeRegistry, FakeConfigTrees) {
    let registry = FakeRegistry::default();
    seed_store(&registry, tenant(), store_id(), true);
    seed_store(&registry, tenant(), shop(1), true);
    let config = FakeConfigTrees::default();
    config.seed_store_layer(
        tenant(),
        store_id(),
        serde_json::json!({ "locale": { "country_code": "VN" } }),
    );
    config.seed_store_layer(
        tenant(),
        shop(1),
        serde_json::json!({ "locale": { "country_code": "JP" } }),
    );
    (registry, config)
}

#[tokio::test]
async fn a_country_grant_reaches_the_stores_whose_locale_names_it_and_a_revoke_takes_it_back() {
    let people = FakePeople::default();
    let (bao, manager) = seed_bao_and_manager(&people).await;
    let (registry, config) = two_countries();
    let router = people_app(
        provisioned_admin(),
        people,
        registry,
        config.clone(),
        Arc::new(NoopAuditRecorder),
    );
    let owner = admin_cookie(&router).await;

    let created = post_grant(
        &router,
        &owner,
        &grant_body(bao, manager, "GRANT_SCOPE_COUNTRY", Some("VN")),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = json_body(created).await;
    let grant_id = body["grant_id"].as_str().expect("an id").to_owned();
    assert_eq!(
        body["stores"][0]["store_id"],
        store_id().as_ulid().to_string()
    );
    assert_eq!(
        body["stores"].as_array().map(Vec::len),
        Some(1),
        "Japan is not reached"
    );
    assert_eq!(
        held_at(&config, store_id(), "C02").await,
        Some((vec!["sales.order.void".to_owned()], Some(50_000)))
    );
    assert_eq!(held_at(&config, shop(1), "C02").await, None);

    let listing = router
        .clone()
        .oneshot(get_with_cookie(
            &format!(
                "/admin/grants?tenant_id={}&employee_id={}",
                tenant().as_ulid(),
                bao.as_ulid()
            ),
            &owner,
        ))
        .await
        .expect("route the listing");
    assert_eq!(listing.status(), StatusCode::OK);
    let rows = json_body(listing).await;
    assert_eq!(rows[0]["scope_kind"], "GRANT_SCOPE_COUNTRY");
    assert_eq!(rows[0]["scope_id"], "VN");
    assert!(rows[0].get("employee_name").is_none(), "ids only");

    let revoked = router
        .clone()
        .oneshot(delete_with_cookie(
            &format!("/admin/grants/{grant_id}?tenant_id={}", tenant().as_ulid()),
            &owner,
        ))
        .await
        .expect("route the revoke");
    assert_eq!(revoked.status(), StatusCode::OK);
    assert_eq!(publish_report(revoked).await, vec![applied(store_id())]);
    assert_eq!(held_at(&config, store_id(), "C02").await, None);

    let again = router
        .clone()
        .oneshot(delete_with_cookie(
            &format!("/admin/grants/{grant_id}?tenant_id={}", tenant().as_ulid()),
            &owner,
        ))
        .await
        .expect("route the revoke");
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn under_the_default_union_a_wider_grant_adds_to_a_store_assignment() {
    let people = FakePeople::default();
    let (alice, _cashier) = seed_a_cashier(&people, store_id()).await;
    let (_bao, manager) = seed_bao_and_manager(&people).await;
    let (registry, config) = two_countries();
    let router = people_app(
        provisioned_admin(),
        people,
        registry,
        config.clone(),
        Arc::new(NoopAuditRecorder),
    );
    let owner = admin_cookie(&router).await;

    let created = post_grant(
        &router,
        &owner,
        &grant_body(alice, manager, "GRANT_SCOPE_TENANT", None),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(
        held_at(&config, store_id(), "C01").await,
        Some((
            vec![
                "billing.discount.apply".to_owned(),
                "sales.order.void".to_owned()
            ],
            Some(50_000)
        )),
        "the store's Cashier and the tenant's Manager add up"
    );

    let twice = post_grant(
        &router,
        &owner,
        &grant_body(alice, manager, "GRANT_SCOPE_TENANT", None),
    )
    .await;
    assert_eq!(twice.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_grant_names_a_known_scope_with_the_id_it_needs() {
    let people = FakePeople::default();
    let (bao, manager) = seed_bao_and_manager(&people).await;
    let (registry, config) = two_countries();
    let router = people_app(
        provisioned_admin(),
        people,
        registry,
        config,
        Arc::new(NoopAuditRecorder),
    );
    let owner = admin_cookie(&router).await;
    let cases = [
        ("GRANT_SCOPE_PLATFORM", None, StatusCode::BAD_REQUEST),
        (
            "GRANT_SCOPE_COUNTRY",
            Some("Vietnam"),
            StatusCode::BAD_REQUEST,
        ),
        ("GRANT_SCOPE_TENANT", Some("VN"), StatusCode::BAD_REQUEST),
        ("GRANT_SCOPE_STORE", None, StatusCode::BAD_REQUEST),
        (
            "GRANT_SCOPE_STORE",
            Some("01J00000000000000000000099"),
            StatusCode::NOT_FOUND,
        ),
    ];
    for (kind, id, status) in cases {
        let refused = post_grant(&router, &owner, &grant_body(bao, manager, kind, id)).await;
        assert_eq!(refused.status(), status, "{kind} {id:?}");
    }
}

async fn preview_of(router: &axum::Router, cookie: &str) -> serde_json::Value {
    let response = router
        .clone()
        .oneshot(get_with_cookie(
            &format!(
                "/admin/people/grant-resolution/preview?tenant_id={}",
                tenant().as_ulid()
            ),
            cookie,
        ))
        .await
        .expect("route the preview");
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

async fn switch_to(
    router: &axum::Router,
    cookie: &str,
    rule: &str,
    digest: &str,
) -> axum::response::Response {
    router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/people/grant-resolution",
            &serde_json::json!({
                "tenant_id": tenant().as_ulid().to_string(),
                "grant_resolution": rule,
                "preview_digest": digest,
            }),
            cookie,
        ))
        .await
        .expect("route the switch")
}

#[tokio::test]
async fn the_preview_names_each_loss_and_the_switch_needs_its_digest() {
    let people = FakePeople::default();
    let (alice, _cashier) = seed_a_cashier(&people, store_id()).await;
    let (_bao, manager) = seed_bao_and_manager(&people).await;
    let (registry, config) = two_countries();
    let router = people_app(
        provisioned_admin(),
        people,
        registry,
        config.clone(),
        Arc::new(NoopAuditRecorder),
    );
    let owner = admin_cookie(&router).await;
    let created = post_grant(
        &router,
        &owner,
        &grant_body(alice, manager, "GRANT_SCOPE_TENANT", None),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let preview = preview_of(&router, &owner).await;
    assert_eq!(preview["grant_resolution"], "GRANT_RESOLUTION_UNION");
    assert_eq!(preview["target"], "GRANT_RESOLUTION_MOST_SPECIFIC");
    assert_eq!(preview["people_affected"], 1);
    assert_eq!(
        preview["stores_affected"], 1,
        "shop 1 has only the tenant grant"
    );
    let loss = &preview["losses"][0];
    assert_eq!(loss["store_id"], store_id().as_ulid().to_string());
    assert_eq!(loss["employee_code"], "C01");
    assert_eq!(
        loss["permissions_lost"],
        serde_json::json!(["sales.order.void"])
    );
    assert_eq!(loss["discount_ceiling_minor_before"], 50_000);
    assert!(loss.get("discount_ceiling_minor_after").is_none());
    let digest = preview["preview_digest"]
        .as_str()
        .expect("a digest")
        .to_owned();

    let stale = switch_to(&router, &owner, "GRANT_RESOLUTION_MOST_SPECIFIC", "0").await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert_eq!(
        held_at(&config, store_id(), "C01")
            .await
            .map(|held| held.0.len()),
        Some(2),
        "a refused switch changes nothing"
    );

    let switched = switch_to(&router, &owner, "GRANT_RESOLUTION_MOST_SPECIFIC", &digest).await;
    assert_eq!(switched.status(), StatusCode::OK);
    assert_eq!(
        publish_report(switched).await,
        vec![applied(store_id()), applied(shop(1))]
    );
    assert_eq!(
        held_at(&config, store_id(), "C01").await,
        Some((vec!["billing.discount.apply".to_owned()], None)),
        "the store's Cashier alone decides there now"
    );
    assert_eq!(
        held_at(&config, shop(1), "C01").await,
        Some((vec!["sales.order.void".to_owned()], Some(50_000))),
        "elsewhere the tenant's Manager still reaches"
    );

    let back = preview_of(&router, &owner).await;
    assert_eq!(back["target"], "GRANT_RESOLUTION_UNION");
    assert_eq!(
        back["people_affected"], 0,
        "union never takes anything away"
    );
}
