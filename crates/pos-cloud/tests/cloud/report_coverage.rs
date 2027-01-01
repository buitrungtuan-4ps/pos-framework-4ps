// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How complete a report is, over the console's route (ADR-0385).

use axum::http::StatusCode;
use pos_cloud::dashboard::{StoredRollups, WholeRollup as _};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::TenantId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::fake_rollups::REPORTED_UNTIL_MS;
use crate::{
    FakeKeys, FakeRollups, admin_cookie, app_with_admin, get, get_with_cookie, json_body,
    provisioned_admin, store_id, tenant,
};

/// A report says up to when its stores have reported, for one store or the chain, to every console role
/// (ADR-0385 decision 5), and never of another tenant's.
#[tokio::test]
async fn a_report_says_up_to_when_its_stores_have_reported() {
    let rollups = FakeRollups::default();
    rollups
        .save(tenant(), store_id(), &StoredRollups::default())
        .await
        .expect("a store");
    let router = http::router(app_with_admin(
        Cloud::new(FakeStore::new()),
        rollups,
        FakeKeys::default(),
        provisioned_admin(),
    ));
    let cookie = admin_cookie(&router).await;
    let read = async |query: String| {
        let uri = format!("/admin/reports/coverage?{query}");
        let answer = router.clone().oneshot(get_with_cookie(&uri, &cookie)).await;
        let answer = answer.expect("route the read");
        assert_eq!(answer.status(), StatusCode::OK, "{uri}");
        json_body(answer).await
    };
    let whole = read(format!("tenant_id={}&to=2026-03-17", tenant())).await;
    assert_eq!(whole["complete"], true, "{whole}");
    assert_eq!(whole["reported_until_ms"], REPORTED_UNTIL_MS);
    let one = read(format!("tenant_id={}&store_id={}", tenant(), store_id())).await;
    assert_eq!(one["stores"], 1);
    let other = TenantId::new(Ulid::from_u128(0xBEEF));
    let none = read(format!("tenant_id={other}")).await;
    assert_eq!(none["stores"], 0);

    let uri = format!("/admin/reports/coverage?tenant_id={}", tenant());
    let refused = router.oneshot(get(&uri, None)).await.expect("route");
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
}
