// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Whether each connection works, and "Thử kết nối" (ADR-0270): the health read and the test,
//! with a fake reach so no test touches the network. Fake data only.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::http::StatusCode;
use pos_cloud::Cloud;
use pos_cloud::audit::{AuditSink, NoopAuditRecorder};
use pos_cloud::http::{self, Reach};
use pos_cloud::integration_runs::{MemoryIntegrationRuns, RunFuture};
use pos_fakes::FakeStore;
use tower::ServiceExt;

use crate::integrations::FakeConnections;
use crate::{
    FakeAdmin, FakeAudit, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, admin_cookie,
    app_all, clock, get_with_cookie, json_body, last_trail_entry, post_with_cookie,
    provisioned_admin, ulid_text,
};

/// An ERP whose form has an address and a required key: not a sandbox, so a test reaches it.
static VENDOR: pos_providers::ProviderDescriptor = pos_providers::ProviderDescriptor {
    provider_id: "erp.health_test",
    family: pos_providers::Family::Erp,
    name_key: "provider.erp.health_test",
    countries: &[],
    fields: &[
        pos_providers::fields::BASE_URL,
        pos_providers::SettingField {
            key: "api_key",
            label_key: "provider.field.api_key",
            kind: pos_providers::FieldKind::Secret { max_len: 64 },
            required: true,
        },
    ],
    capabilities: &[],
    sandbox: false,
};

/// A reach that answers what the test sets, and remembers that it was asked.
#[derive(Default)]
struct FakeReach {
    up: AtomicBool,
    asked: AtomicBool,
}

impl Reach for FakeReach {
    fn reach<'a>(&'a self, _url: &'a str) -> RunFuture<'a, bool> {
        self.asked.store(true, Ordering::SeqCst);
        let up = self.up.load(Ordering::SeqCst);
        Box::pin(async move { up })
    }
}

fn app(reach: Arc<FakeReach>, audit: FakeAudit) -> axum::Router {
    let admin: FakeAdmin = provisioned_admin();
    let connections = FakeConnections::default();
    let providers = Arc::new(pos_providers::Registry::new([&VENDOR]).expect("valid"));
    let keys = Some(crate::sealing_keys::file_keys(
        "health",
        &pos_cloud::connections::ConnectionSecret::new("cd".repeat(32)),
    ));
    let main = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(main)
        .merge(http::connection_router(
            connections.clone(),
            Arc::clone(&providers),
            keys.clone(),
            admin.clone(),
            clock(),
            Arc::new(NoopAuditRecorder),
            None,
        ))
        .merge(http::integration_health_router(
            connections,
            Arc::new(MemoryIntegrationRuns::default()),
            providers,
            keys,
            reach,
            admin,
            clock(),
            Arc::new(AuditSink::new(audit)),
        ))
}

#[tokio::test]
async fn a_connection_is_not_run_until_tested_then_ok_or_unreachable_and_never_shows_its_key() {
    let reach = Arc::new(FakeReach::default());
    let audit = FakeAudit::default();
    let router = app(Arc::clone(&reach), audit.clone());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let plaintext = "fake-key-never-shown";
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/integrations/connections",
            &serde_json::json!({
                "tenant_id": tenant,
                "provider_id": "erp.health_test",
                "scope_level": "CONNECTION_SCOPE_TENANT",
                "display_name": "Ledger (fake)",
                "settings": { "base_url": "https://ledger.example" },
                "secrets": { "api_key": plaintext },
            }),
            &cookie,
        ))
        .await
        .expect("route the create");
    assert_eq!(created.status(), StatusCode::CREATED);
    let id = json_body(created).await["connection_id"]
        .as_str()
        .expect("an id")
        .to_owned();

    let health = |router: axum::Router| {
        let cookie = cookie.clone();
        let tenant = tenant.clone();
        async move {
            let answer = router
                .oneshot(get_with_cookie(
                    &format!("/admin/integrations/health?tenant_id={tenant}"),
                    &cookie,
                ))
                .await
                .expect("route the read");
            assert_eq!(answer.status(), StatusCode::OK);
            json_body(answer).await
        }
    };
    let test = |router: axum::Router| {
        let cookie = cookie.clone();
        let uri = format!("/admin/integrations/connections/{id}/test?tenant_id={tenant}");
        async move {
            let answer = router
                .oneshot(post_with_cookie(&uri, &serde_json::json!({}), &cookie))
                .await
                .expect("route the test");
            assert_eq!(answer.status(), StatusCode::OK);
            json_body(answer).await
        }
    };

    let before = health(router.clone()).await;
    assert_eq!(before[0]["status"], "INTEGRATION_HEALTH_NOT_RUN");

    reach.up.store(true, Ordering::SeqCst);
    let passed = test(router.clone()).await;
    assert_eq!(passed["outcome"], "INTEGRATION_RUN_OK");
    assert!(
        reach.asked.load(Ordering::SeqCst),
        "the vendor's address was tried"
    );
    let ok = health(router.clone()).await;
    assert_eq!(ok[0]["status"], "INTEGRATION_HEALTH_OK");
    assert!(ok[0]["last_ok_time_ms"].is_i64());

    reach.up.store(false, Ordering::SeqCst);
    let failed = test(router.clone()).await;
    assert_eq!(failed["reason"], "INTEGRATION_REASON_UNREACHABLE");
    let down = health(router.clone()).await;
    assert_eq!(down[0]["status"], "INTEGRATION_HEALTH_ERROR");
    assert_eq!(down[0]["reason"], "INTEGRATION_REASON_UNREACHABLE");
    assert_eq!(down[0]["runs"].as_array().map(Vec::len), Some(2));

    for answer in [before, passed, ok, failed, down] {
        assert!(
            !answer.to_string().contains(plaintext),
            "no key in {answer}"
        );
        assert!(
            !answer.to_string().contains("ledger.example"),
            "no setting in {answer}"
        );
    }
    assert!(
        last_trail_entry(&audit, "integrations.connection.test")
            .await
            .is_some(),
        "each test is audited"
    );
}
