// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rollup reset and the revenue exports: fees by code (ADR-0159 decision 4) and tax by
//! component (ADR-0168 decision 5).

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::{AuditSink, AuditStore};
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::dashboard::{StoredRollups, WholeRollup};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_ports::event_store::LogPosition;
use pos_proto::ids::{EventId, StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeAudit, FakeKeys, FakeRollups, admin_cookie, app_with_admin, get_with_cookie,
    json_body, post_json, post_with_cookie, provisioned_admin, role_session_cookie, store_id,
    tenant, text_body,
};

#[tokio::test]
async fn rollups_reset_clears_the_cursor_so_the_projector_replays() {
    // A rollup seeded with an advanced cursor and a day of activity.
    let rollups = FakeRollups::default();
    let seeded = StoredRollups {
        cursor: Some(LogPosition {
            position: 9,
            event_id: EventId::new(Ulid::from_u128(0x00C0_FFEE)),
        }),
        ..StoredRollups::default()
    };
    rollups
        .save(tenant(), store_id(), &seeded)
        .await
        .expect("seed the rollup");

    let router = http::router(app_with_admin(
        Cloud::new(FakeStore::new()),
        rollups.clone(),
        FakeKeys::default(),
        provisioned_admin(),
    ));
    let tenant_ulid = tenant().as_ulid().to_string();
    let store_ulid = store_id().as_ulid().to_string();
    let uri = format!("/admin/stores/{store_ulid}/rollups/reset?tenant_id={tenant_ulid}");

    // Closed without a session.
    let unauth = router
        .clone()
        .oneshot(post_json(&uri, &serde_json::json!({})))
        .await
        .expect("route");
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // With a session, the cursor is cleared so the next projector pass re-folds from the log.
    let cookie = admin_cookie(&router).await;
    let reset = router
        .oneshot(post_with_cookie(&uri, &serde_json::json!({}), &cookie))
        .await
        .expect("route");
    assert_eq!(reset.status(), StatusCode::NO_CONTENT);
    let after = rollups.load(tenant(), store_id()).await.expect("load");
    assert!(
        after.cursor.is_none() && after.days.is_empty(),
        "reset returns the rollup to the empty default, so the projector replays from the start"
    );
}

/// The stores of one tenant, compared in one read: the highest first, a page at a time, for a role
/// that may see revenue and for nobody else.
#[tokio::test]
async fn the_stores_are_compared_by_revenue_in_one_read() {
    let rollups = FakeRollups::default();
    for index in 1..=30_u32 {
        let store = StoreId::new(Ulid::from_u128(u128::from(index)));
        let mut stored = StoredRollups::default();
        for date in ["2026-12-01", "2026-12-02"] {
            let day = pos_cloud_reports::types::DailyRevenue {
                net: i64::from(index),
                ..Default::default()
            };
            stored.revenue.insert(date.to_owned(), day);
        }
        rollups.save(tenant(), store, &stored).await.expect("seed");
    }
    let admin = provisioned_admin();
    let router = http::router(app_with_admin(
        Cloud::new(FakeStore::new()),
        rollups,
        FakeKeys::default(),
        admin.clone(),
    ));
    let read = |query: &str, cookie: &str| {
        let uri = format!(
            "/admin/reports/revenue-by-store?tenant_id={}{query}",
            tenant()
        );
        let router = router.clone();
        let request = get_with_cookie(&uri, cookie);
        async move { router.oneshot(request).await.expect("route the comparison") }
    };
    let owner = admin_cookie(&router).await;

    let page = json_body(read("&limit=12&offset=24", &owner).await).await;
    assert_eq!(page["total"], 30);
    assert_eq!(page["items"].as_array().expect("rows").len(), 6);
    let first = json_body(read("&limit=1", &owner).await).await;
    assert_eq!(
        first["items"][0]["net"], 60,
        "both days of the store that took the most"
    );

    for query in ["", "&limit=0", "&limit=5&from=yesterday"] {
        assert_eq!(
            read(query, &owner).await.status(),
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-compare").await;
    assert_eq!(read("&limit=5", &ops).await.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_fees_export_is_a_row_per_day_per_code_and_needs_the_revenue_permission() {
    // Seeded directly, in the stored blob's own shape, as the roster's read is: what is under test
    // is the route. The fold that fills `by_fee` has its own tests, and so has its
    // materialised-equals-a-re-scan property.
    let day = |date: &str, by_fee: serde_json::Value| {
        serde_json::json!({
            "business_date": date, "currency_code": "VND", "bills": 4, "gross": 400_000,
            "reductions": 0, "service_charge": 20_000, "tax": 32_000, "net": 452_000,
            "by_item": {}, "by_fee": by_fee,
        })
    };
    let seeded: StoredRollups =
        serde_json::from_value(serde_json::json!({ "days": {}, "revenue": {
            "2026-03-15": day("2026-03-15", serde_json::json!({
                "SVC": { "name": "Service charge", "bills": 3, "amount": 15_000, "tax": 1_200 },
                "PACK": { "name": "Packaging", "bills": 1, "amount": 5_000, "tax": 0 },
            })),
            "2026-03-16": day("2026-03-16", serde_json::json!({})),
            "2026-03-17": day("2026-03-17", serde_json::json!({
                "SVC": { "name": "Phí phục vụ", "bills": 2, "amount": 10_000, "tax": 800 },
            })),
        }}))
        .expect("a stored rollup");
    let rollups = FakeRollups::default();
    rollups
        .save(tenant(), store_id(), &seeded)
        .await
        .expect("seed the revenue");
    let audit = FakeAudit::default();
    let admin = provisioned_admin();
    let app = app_with_admin(
        Cloud::new(FakeStore::new()),
        rollups,
        FakeKeys::default(),
        admin.clone(),
    );
    let router = http::router(app.with_audit(Arc::new(AuditSink::new(audit.clone()))));
    let uri = format!(
        "/admin/stores/{}/revenue/fees/export?tenant_id={}&from=2026-03-15&to=2026-03-17",
        store_id().as_ulid(),
        tenant().as_ulid()
    );

    // A fee's takings are prices, so T2: a role that may read the console but not revenue is
    // refused, as the revenue export refuses it.
    for (role, token) in [
        (AdminRole::Viewer, "viewer-fees"),
        (AdminRole::Ops, "ops-fees"),
    ] {
        let cookie = role_session_cookie(&admin, role, token).await;
        let refused = router
            .clone()
            .oneshot(get_with_cookie(&uri, &cookie))
            .await
            .expect("route the export");
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{role:?}");
    }

    let cookie = role_session_cookie(&admin, AdminRole::Admin, "admin-fees").await;
    let exported = router
        .oneshot(get_with_cookie(&uri, &cookie))
        .await
        .expect("route the export");
    assert_eq!(exported.status(), StatusCode::OK);
    let headers = exported.headers();
    assert_eq!(
        [&headers["content-type"], &headers["content-disposition"]],
        [
            "text/csv; charset=utf-8",
            "attachment; filename=\"revenue-fees.csv\""
        ]
    );
    // One row per day per code, oldest day first and then by code; the day with no fee has none.
    assert_eq!(
        text_body(exported).await,
        "business_date,currency_code,fee_code,fee_name,bills,amount,tax,reported_until,complete\n\
         2026-03-15,VND,PACK,Packaging,1,5000,0,2026-03-20T00:00:00Z,true\n\
         2026-03-15,VND,SVC,Service charge,3,15000,1200,2026-03-20T00:00:00Z,true\n\
         2026-03-17,VND,SVC,Phí phục vụ,2,10000,800,2026-03-20T00:00:00Z,true\n"
    );

    // Audited by the rows it exported, never their contents.
    let recorded = audit.list(None, 10).await.expect("list audit entries");
    let entry = recorded
        .iter()
        .find(|entry| entry.action == "reports.export_revenue_fees")
        .expect("the export was recorded");
    assert_eq!(
        (
            entry.tenant_id,
            entry.entity_id.clone(),
            entry.after.clone()
        ),
        (
            Some(tenant()),
            store_id().to_string(),
            Some(serde_json::json!({ "domain": "revenue_fees", "rows": 3 }))
        )
    );
}

/// A day of a store's revenue in the stored blob's own shape, with `by_tax_component` where the day
/// recorded any. What is under test is the route; the fold that fills it has its own tests.
pub(crate) fn taxed_day(
    date: &str,
    currency: &str,
    components: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut day = serde_json::json!({
        "business_date": date, "currency_code": currency, "bills": 2, "gross": 200_000,
        "reductions": 0, "service_charge": 0, "tax": 10_000, "net": 210_000,
        "by_item": {}, "by_fee": {},
    });
    if let Some(components) = components {
        day["by_tax_component"] = components;
    }
    day
}

/// The router over a rollup store seeded with `revenue`, a store's days by date, and the admin and
/// the audit recorder it answers with.
pub(crate) async fn tax_export_app(
    revenue: serde_json::Value,
) -> (axum::Router, FakeAdmin, FakeAudit) {
    let seeded: StoredRollups =
        serde_json::from_value(serde_json::json!({ "days": {}, "revenue": revenue }))
            .expect("a stored rollup");
    let rollups = FakeRollups::default();
    rollups
        .save(tenant(), store_id(), &seeded)
        .await
        .expect("seed the revenue");
    let audit = FakeAudit::default();
    let admin = provisioned_admin();
    let app = app_with_admin(
        Cloud::new(FakeStore::new()),
        rollups,
        FakeKeys::default(),
        admin.clone(),
    );
    let router = http::router(app.with_audit(Arc::new(AuditSink::new(audit.clone()))));
    (router, admin, audit)
}

/// The tax export of [`store_id`] from 2026-03-15 to 2026-03-17.
pub(crate) fn tax_export_uri() -> String {
    format!(
        "/admin/stores/{}/revenue/tax/export?tenant_id={}&from=2026-03-15&to=2026-03-17",
        store_id().as_ulid(),
        tenant().as_ulid()
    )
}

/// What the audit trail recorded of the tax exports: the tenant, the store and the entry's value.
pub(crate) async fn tax_exports_audited(
    audit: &FakeAudit,
) -> Vec<(Option<TenantId>, String, Option<serde_json::Value>)> {
    let recorded = audit.list(None, 10).await.expect("list audit entries");
    recorded
        .iter()
        .filter(|entry| entry.action == "reports.export_revenue_tax")
        .map(|entry| {
            (
                entry.tenant_id,
                entry.entity_id.clone(),
                entry.after.clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_tax_export_is_a_row_per_day_per_component_and_rate_and_needs_the_revenue_permission() {
    let gst = |tax: i64| {
        Some(serde_json::json!([
            { "component_name": "CGST", "rate_basis_points": 250, "tax": tax },
            { "component_name": "SGST", "rate_basis_points": 250, "tax": tax },
        ]))
    };
    let (router, admin, audit) = tax_export_app(serde_json::json!({
        // Outside the window, on either side of it.
        "2026-03-14": taxed_day("2026-03-14", "INR", gst(9)),
        "2026-03-15": taxed_day("2026-03-15", "INR", Some(serde_json::json!([
            { "component_name": "CGST", "rate_basis_points": 250, "tax": 2_500 },
            { "component_name": "CGST", "rate_basis_points": 900, "tax": 900 },
            { "component_name": "SGST", "rate_basis_points": 250, "tax": 2_500 },
            { "component_name": "SGST", "rate_basis_points": 900, "tax": 900 },
        ]))),
        // A day stored before components, which has none.
        "2026-03-16": taxed_day("2026-03-16", "INR", None),
        "2026-03-17": taxed_day("2026-03-17", "INR", gst(5_000)),
        "2026-03-18": taxed_day("2026-03-18", "INR", gst(9)),
    }))
    .await;

    // The tax on prices is T2, as the prices are.
    for (role, token) in [
        (AdminRole::Viewer, "viewer-tax"),
        (AdminRole::Ops, "ops-tax"),
    ] {
        let cookie = role_session_cookie(&admin, role, token).await;
        let refused = router
            .clone()
            .oneshot(get_with_cookie(&tax_export_uri(), &cookie))
            .await
            .expect("route the export");
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{role:?}");
    }

    let cookie = role_session_cookie(&admin, AdminRole::Admin, "admin-tax").await;
    let exported = router
        .oneshot(get_with_cookie(&tax_export_uri(), &cookie))
        .await
        .expect("route the export");
    assert_eq!(exported.status(), StatusCode::OK);
    let headers = exported.headers();
    assert_eq!(
        [&headers["content-type"], &headers["content-disposition"]],
        [
            "text/csv; charset=utf-8",
            "attachment; filename=\"revenue-tax.csv\""
        ]
    );
    // One row per day per name and rate, oldest day first and then by name and rate, in the
    // window only; the day with none has no row.
    assert_eq!(
        text_body(exported).await,
        "business_date,currency_code,component_name,rate_basis_points,tax,reported_until,complete\n\
         2026-03-15,INR,CGST,250,2500,2026-03-20T00:00:00Z,true\n\
         2026-03-15,INR,CGST,900,900,2026-03-20T00:00:00Z,true\n\
         2026-03-15,INR,SGST,250,2500,2026-03-20T00:00:00Z,true\n\
         2026-03-15,INR,SGST,900,900,2026-03-20T00:00:00Z,true\n\
         2026-03-17,INR,CGST,250,5000,2026-03-20T00:00:00Z,true\n\
         2026-03-17,INR,SGST,250,5000,2026-03-20T00:00:00Z,true\n"
    );
    // Audited by the rows it held, never their contents.
    assert_eq!(
        tax_exports_audited(&audit).await,
        [(
            Some(tenant()),
            store_id().to_string(),
            Some(serde_json::json!({ "domain": "revenue_tax", "rows": 6 }))
        )]
    );
}

#[tokio::test]
async fn a_store_whose_tax_table_names_no_components_exports_only_the_tax_header() {
    // A Vietnamese store's days, stored with no such key, as every one is.
    let (router, admin, audit) = tax_export_app(serde_json::json!({
        "2026-03-15": taxed_day("2026-03-15", "VND", None),
        "2026-03-16": taxed_day("2026-03-16", "VND", None),
    }))
    .await;
    let cookie = role_session_cookie(&admin, AdminRole::Admin, "admin-tax").await;
    let exported = router
        .oneshot(get_with_cookie(&tax_export_uri(), &cookie))
        .await
        .expect("route the export");
    assert_eq!(exported.status(), StatusCode::OK);
    assert_eq!(
        text_body(exported).await,
        "business_date,currency_code,component_name,rate_basis_points,tax,reported_until,complete\n"
    );
    assert_eq!(
        tax_exports_audited(&audit).await,
        [(
            Some(tenant()),
            store_id().to_string(),
            Some(serde_json::json!({ "domain": "revenue_tax", "rows": 0 }))
        )]
    );
}
