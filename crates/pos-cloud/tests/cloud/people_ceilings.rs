// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A role's discount ceiling per currency
//! ([ADR-0303](../../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)): each
//! store's node carries the figure in its own currency, a `PATCH` without the list keeps it, and a
//! bad list is refused by name.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::{AuditRecorder, AuditSink, NoopAuditRecorder};
use pos_cloud::people::{
    AssignmentId, AssignmentScope, AssignmentStore, NewAssignment, RoleTemplateId,
};
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeAudit, FakeConfigTrees, FakePeople, FakeRegistry, admin_cookie, etag_of, get_with_cookie,
    json_body, patch_with_etag, people_app, provisioned_admin, publish_people, seed_a_cashier,
    seed_store, staff_at, store_id, tenant,
};

fn shop() -> StoreId {
    StoreId::new(Ulid::from_u128(0x6301))
}

/// The ceiling a store's node gives Alice (`C01`).
async fn ceiling_at(config: &FakeConfigTrees, store: StoreId) -> Option<i64> {
    staff_at(config, store)
        .await
        .into_iter()
        .find(|member| member["code"] == "C01")
        .and_then(|member| member["discount_ceiling_minor"].as_i64())
}

/// Alice, Cashier at our store (India, INR) and at the shop (Vietnam, VND), and the router.
async fn two_currencies() -> (axum::Router, FakeConfigTrees, String, RoleTemplateId) {
    two_currencies_audited(Arc::new(NoopAuditRecorder)).await
}

/// [`two_currencies`], recording its audit trail into `audit`.
async fn two_currencies_audited(
    audit: Arc<dyn AuditRecorder>,
) -> (axum::Router, FakeConfigTrees, String, RoleTemplateId) {
    let people = FakePeople::default();
    let (alice, cashier) = seed_a_cashier(&people, store_id()).await;
    AssignmentStore::assign(
        &people,
        &NewAssignment {
            assignment_id: AssignmentId::new(Ulid::from_u128(2)),
            tenant_id: tenant(),
            employee_id: alice,
            scope: AssignmentScope::Store(shop()),
            role_template_id: cashier,
        },
    )
    .await
    .expect("assign at the shop");
    let registry = FakeRegistry::default();
    seed_store(&registry, tenant(), store_id(), true);
    seed_store(&registry, tenant(), shop(), true);
    let config = FakeConfigTrees::default();
    for (store, country, currency) in [(store_id(), "IN", "INR"), (shop(), "VN", "VND")] {
        config.seed_store_layer(
            tenant(),
            store,
            serde_json::json!({ "locale": { "country_code": country, "currency_code": currency } }),
        );
    }
    let router = people_app(provisioned_admin(), people, registry, config.clone(), audit);
    let owner = admin_cookie(&router).await;
    (router, config, owner, cashier)
}

/// The role as read, with its version.
async fn read_role(
    router: &axum::Router,
    owner: &str,
    role: RoleTemplateId,
) -> (String, serde_json::Value) {
    let uri = format!(
        "/admin/roles/{}?tenant_id={}",
        role.as_ulid(),
        tenant().as_ulid()
    );
    let response = router
        .clone()
        .oneshot(get_with_cookie(&uri, owner))
        .await
        .expect("route the read");
    let etag = etag_of(&response);
    (etag, json_body(response).await)
}

/// A `PATCH` of the Cashier, with `discount_ceilings` only when given.
async fn patch_role(
    router: &axum::Router,
    owner: &str,
    (role, etag): (RoleTemplateId, &str),
    ceilings: Option<serde_json::Value>,
) -> axum::response::Response {
    let mut body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "name": "Cashier",
        "permissions": ["billing.discount.apply"],
        "discount_ceiling_minor": 100_000,
        "status": "active",
    });
    if let Some(ceilings) = ceilings {
        body["discount_ceilings"] = ceilings;
    }
    let uri = format!("/admin/roles/{}", role.as_ulid());
    router
        .clone()
        .oneshot(patch_with_etag(&uri, &body, owner, etag))
        .await
        .expect("route the update")
}

#[tokio::test]
async fn each_store_gets_its_currencys_ceiling_and_a_patch_without_the_list_keeps_it() {
    let (router, config, owner, cashier) = two_currencies().await;
    let (etag, _) = read_role(&router, &owner, cashier).await;
    let list = serde_json::json!([
        { "currency_code": "VND", "amount_minor": 150_000 },
        { "currency_code": "INR", "amount_minor": 2_500 },
    ]);
    let updated = patch_role(&router, &owner, (cashier, &etag), Some(list)).await;
    assert_eq!(updated.status(), StatusCode::NO_CONTENT);
    publish_people(&router, &owner, store_id()).await;
    publish_people(&router, &owner, shop()).await;
    assert_eq!(ceiling_at(&config, store_id()).await, Some(2_500), "₹25.00");
    assert_eq!(
        ceiling_at(&config, shop()).await,
        Some(150_000),
        "150,000 ₫"
    );

    let (etag, role) = read_role(&router, &owner, cashier).await;
    let sorted = serde_json::json!([
        { "currency_code": "INR", "amount_minor": 2_500 },
        { "currency_code": "VND", "amount_minor": 150_000 },
    ]);
    assert_eq!(role["discount_ceilings"], sorted);
    let kept = patch_role(&router, &owner, (cashier, &etag), None).await;
    assert_eq!(kept.status(), StatusCode::NO_CONTENT);
    let (_, role) = read_role(&router, &owner, cashier).await;
    assert_eq!(role["discount_ceilings"], sorted, "absent keeps the list");
}

#[tokio::test]
async fn role_update_records_the_list_the_role_keeps_when_a_patch_leaves_it_out() {
    let audit = FakeAudit::default();
    let (router, _config, owner, cashier) =
        two_currencies_audited(Arc::new(AuditSink::new(audit.clone()))).await;
    let (etag, _) = read_role(&router, &owner, cashier).await;
    let list = serde_json::json!([{ "currency_code": "INR", "amount_minor": 2_500 }]);
    let updated = patch_role(&router, &owner, (cashier, &etag), Some(list.clone())).await;
    assert_eq!(updated.status(), StatusCode::NO_CONTENT);
    let (etag, _) = read_role(&router, &owner, cashier).await;
    let kept = patch_role(&router, &owner, (cashier, &etag), None).await;
    assert_eq!(kept.status(), StatusCode::NO_CONTENT);

    let entries = audit.entries.lock().expect("lock").clone();
    let recorded: Vec<_> = entries
        .iter()
        .filter(|entry| entry.action == "role.update")
        .map(|entry| {
            entry
                .after
                .as_ref()
                .map(|after| after["discount_ceilings"].clone())
        })
        .collect();
    assert_eq!(recorded, vec![Some(list.clone()), Some(list)]);
}

#[tokio::test]
async fn a_bad_list_is_refused_by_name_and_writes_nothing() {
    let (router, _config, owner, cashier) = two_currencies().await;
    let (etag, _) = read_role(&router, &owner, cashier).await;
    for bad in [
        serde_json::json!([{ "currency_code": "inr", "amount_minor": 1 }]),
        serde_json::json!([{ "currency_code": "INR", "amount_minor": -1 }]),
        serde_json::json!([
            { "currency_code": "INR", "amount_minor": 1 },
            { "currency_code": "INR", "amount_minor": 2 },
        ]),
    ] {
        let refused = patch_role(&router, &owner, (cashier, &etag), Some(bad.clone())).await;
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{bad}");
        let error = json_body(refused).await;
        assert_eq!(
            error["error"]["details"][0]["field"], "discount_ceilings",
            "{bad}"
        );
    }
    let (_, role) = read_role(&router, &owner, cashier).await;
    assert_eq!(role["discount_ceilings"], serde_json::json!([]));
}
