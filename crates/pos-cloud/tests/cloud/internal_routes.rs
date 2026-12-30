// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `/internal` shared secret (ADR-0097), and the reconciliation diff's in-memory store.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::http;
use pos_cloud::reconcile::{
    DayComparison, DayGap, DayStore, HeldDay, ReconcileError, ReconcileRun, ReconcileRunStore,
    ReconcileStore, StoreDay,
};
use pos_proto::Timestamp;
use pos_proto::ids::{EventId, StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    FakeKeys, FakeOtaReports, clock, get_with_cookie, json_body, ota_report_app, provisioned_admin,
    report_body, role_session_cookie, store_id, tenant,
};

/// A `POST` to an `/internal` route with a wrong key, or none at all.
pub(crate) fn post_internal_with(
    uri: &str,
    body: &serde_json::Value,
    key: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(key) = key {
        builder = builder.header("X-Pos-Internal-Key", key);
    }
    builder
        .body(Body::from(body.to_string()))
        .expect("build the request")
}

#[tokio::test]
async fn the_internal_routes_refuse_a_request_without_the_shared_secret() {
    // All three, because the guard is threaded per handler rather than applied as one layer, so
    // "the other two are covered" is not something the type system says here.
    let reconcile_body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id().as_ulid().to_string(),
        "event_ids": [event_ulid(1)],
    });
    let cases: Vec<(&str, serde_json::Value, axum::Router)> = vec![
        (
            "/internal/reconcile",
            reconcile_body,
            http::reconcile_router(
                FakeReconcile::with_present(HashSet::new()),
                provisioned_admin(),
                clock(),
                Some(internal_secret()),
                FakeKeys::default(),
            ),
        ),
        (
            "/internal/ota/report",
            report_body(None),
            ota_report_app(FakeOtaReports::default()),
        ),
    ];

    for (uri, body, router) in cases {
        for key in [None, Some("not-the-secret"), Some("")] {
            let response = router
                .clone()
                .oneshot(post_internal_with(uri, &body, key))
                .await
                .expect("route the request");
            assert_eq!(
                response.status(),
                StatusCode::NOT_FOUND,
                "{uri} with key {key:?} must be refused"
            );
            // A `404`, and the same one every time: `403` would confirm the route is there, which is
            // what the proxy denies and ADR-0050's activation refusal both decline to confirm.
            let envelope = json_body(response).await;
            assert_eq!(envelope["error"]["status"], "NOT_FOUND", "got {envelope}");
            assert_eq!(envelope["error"]["message"], "no such route");
        }
    }
}

#[tokio::test]
async fn the_admin_reconcile_read_does_not_want_the_internal_key() {
    // `/admin/reconcile` shares a router with `/internal/reconcile`, which is exactly why the guard
    // is on the handler and not the router: a console read behind a permission must not start
    // demanding a secret only the cloud operator holds.
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Owner, "owner-token").await;
    let router = http::reconcile_router(
        FakeReconcile::with_present(HashSet::new()),
        admin,
        clock(),
        Some(internal_secret()),
        FakeKeys::default(),
    );
    let tenant_ulid = tenant().as_ulid().to_string();
    let response = router
        .oneshot(get_with_cookie(
            &format!("/admin/reconcile?tenant_id={tenant_ulid}"),
            &cookie,
        ))
        .await
        .expect("route the read");
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "the console read is reached without any `X-Pos-Internal-Key`"
    );
}

#[tokio::test]
async fn an_internal_route_with_no_secret_configured_refuses_rather_than_admits() {
    // `CloudConfig::validate` means a booted process always has one, so this is the fork-that-wires-
    // the-router-by-hand case. It must land closed.
    let router = http::ota_report_router(
        FakeOtaReports::default(),
        clock(),
        FakeKeys::default(),
        None,
        None,
    );
    let response = router
        .oneshot(post_internal("/internal/ota/report", &report_body(None)))
        .await
        .expect("route the report");
    assert_eq!(
        response.status(),
        StatusCode::NOT_FOUND,
        "an unconfigured secret closes the route, it does not open it"
    );
}

/// A reconciliation store that "has" a fixed set of ids; the missing ones are the complement. It also
/// records the runs it is asked to persist, so a test can assert the history was written.
#[derive(Clone, Default)]
pub(crate) struct FakeReconcile {
    present: HashSet<EventId>,
    runs: Arc<Mutex<Vec<(TenantId, ReconcileRun)>>>,
    /// The days it holds (ADR-0381), and the gaps it was asked to keep.
    pub(crate) days: Arc<Mutex<Vec<HeldDay>>>,
    pub(crate) gaps: Arc<Mutex<Vec<DayGap>>>,
}

impl DayStore for FakeReconcile {
    async fn held_days(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _days: &[StoreDay],
    ) -> Result<Vec<HeldDay>, ReconcileError> {
        Ok(self.days.lock().expect("lock").clone())
    }

    async fn settle_gaps(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        found: &DayComparison,
        keep: bool,
        _now: Timestamp,
    ) -> Result<(), ReconcileError> {
        let mut kept = self.gaps.lock().expect("lock");
        if keep {
            kept.clone_from(&found.gaps);
        } else {
            kept.retain(|kept| {
                found
                    .gaps
                    .iter()
                    .any(|gap| gap.business_date == kept.business_date)
            });
        }
        Ok(())
    }
}

impl FakeReconcile {
    pub(crate) fn with_present(present: HashSet<EventId>) -> Self {
        Self {
            present,
            ..Self::default()
        }
    }

    pub(crate) fn recorded(&self) -> Vec<(TenantId, ReconcileRun)> {
        self.runs.lock().expect("lock").clone()
    }
}

impl ReconcileStore for FakeReconcile {
    async fn absent_event_ids(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        candidates: &[EventId],
    ) -> Result<Vec<EventId>, ReconcileError> {
        Ok(candidates
            .iter()
            .filter(|id| !self.present.contains(id))
            .copied()
            .collect())
    }
}

impl ReconcileRunStore for FakeReconcile {
    async fn record_run(&self, tenant: TenantId, run: &ReconcileRun) -> Result<(), ReconcileError> {
        self.runs.lock().expect("lock").push((tenant, run.clone()));
        Ok(())
    }

    async fn list_runs(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        limit: u32,
    ) -> Result<Vec<ReconcileRun>, ReconcileError> {
        let mut runs: Vec<ReconcileRun> = self
            .runs
            .lock()
            .expect("lock")
            .iter()
            .filter(|(row_tenant, run)| {
                *row_tenant == tenant && store.is_none_or(|wanted| run.store == wanted)
            })
            .map(|(_, run)| run.clone())
            .collect();
        // Newest first, exactly as the SQL adapter orders by `ran_at DESC`.
        runs.sort_by(|a, b| b.ran_at.cmp(&a.ran_at));
        runs.truncate(limit as usize);
        Ok(runs)
    }
}

/// The `/internal` shared secret the test routers are built with
/// ([ADR-0097](../../../docs/adr/0097-internal-route-authentication.md)).
pub(crate) fn internal_secret() -> pos_cloud::config::InternalSecret {
    pos_cloud::config::InternalSecret::new("test-internal-shared-secret-0123456789abcdef")
}

/// A `POST` to an `/internal` route, carrying the shared secret the test routers expect.
pub(crate) fn post_internal(uri: &str, body: &serde_json::Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("X-Pos-Internal-Key", internal_secret().expose())
        .body(Body::from(body.to_string()))
        .expect("build the request")
}

/// An event id ULID string for the small integer `n`.
pub(crate) fn event_ulid(n: u128) -> String {
    Ulid::from_u128(n).to_string()
}
