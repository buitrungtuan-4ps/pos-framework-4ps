// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/config/checks`: what a check is started over, one at a time, and what each role reads of it
//! (ADR-0382).

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::audit::AuditSink;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::change_checks::{
    ChangeCheck, ChangeCheckError, ChangeChecks, ChangedStore, CheckCounts, CheckStatus,
    FoundChange, NewChangeCheck, NodeCounts, StoreToCheck,
};
use pos_cloud::http;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    FakeAudit, FakeConfigTrees, FakeRegistry, FakeStoreGroups, clock, get_with_cookie, json_body,
    post_with_cookie, provisioned_admin, role_session_cookie, seed_store, tenant,
};

/// The newest check and what it was started with. What a check finds is made up: seven stores under
/// each of `menu` and `tax`.
#[derive(Clone, Default)]
struct FakeChecks {
    started: Arc<Mutex<Vec<NewChangeCheck>>>,
}

fn made_up(node: &str) -> NodeCounts {
    NodeCounts {
        node: node.to_owned(),
        changed: 7,
        refused: 0,
    }
}

impl ChangeChecks for FakeChecks {
    async fn start(&self, check: &NewChangeCheck) -> Result<bool, ChangeCheckError> {
        let mut started = self.started.lock().expect("lock");
        let free = started.is_empty();
        if free {
            started.push(check.clone());
        }
        Ok(free)
    }

    async fn newest(&self, _tenant_id: TenantId) -> Result<Option<ChangeCheck>, ChangeCheckError> {
        let started = self.started.lock().expect("lock");
        Ok(started.last().map(|check| ChangeCheck {
            id: check.id.clone(),
            tenant_id: check.tenant_id,
            status: CheckStatus::Checking,
            scope: check.scope.clone(),
            nodes: check.nodes.clone(),
            created_by: check.created_by.clone(),
            created_at_ms: 1,
            updated_at_ms: 2,
        }))
    }

    async fn at_work(&self) -> Result<Vec<ChangeCheck>, ChangeCheckError> {
        Ok(Vec::new())
    }

    async fn unchecked(
        &self,
        _check: &ChangeCheck,
        _limit: usize,
    ) -> Result<Vec<StoreToCheck>, ChangeCheckError> {
        Ok(Vec::new())
    }

    async fn record(
        &self,
        _check: &ChangeCheck,
        _store_id: StoreId,
        _result: Result<&[FoundChange], &str>,
    ) -> Result<(), ChangeCheckError> {
        Ok(())
    }

    async fn finish(&self, _check: &ChangeCheck) -> Result<bool, ChangeCheckError> {
        Ok(false)
    }

    async fn counts(
        &self,
        _tenant_id: TenantId,
        _id: &str,
        withheld: &[&str],
    ) -> Result<CheckCounts, ChangeCheckError> {
        let nodes = ["menu", "tax"].into_iter();
        Ok(CheckCounts {
            stores: 9,
            checked: 8,
            refused: 1,
            changed: 7,
            nodes: nodes
                .filter(|node| !withheld.contains(node))
                .map(made_up)
                .collect(),
        })
    }

    async fn stores(
        &self,
        _tenant_id: TenantId,
        _id: &str,
        _node: Option<&str>,
        after: Option<StoreId>,
        limit: usize,
    ) -> Result<Vec<ChangedStore>, ChangeCheckError> {
        Ok((1..=7)
            .map(|seed| StoreId::new(Ulid::from_u128(seed)))
            .filter(|store| after.is_none_or(|after| *store > after))
            .take(limit)
            .map(|store_id| ChangedStore {
                store_id,
                fields: Some(1),
                refusal: None,
            })
            .collect())
    }
}

struct App {
    router: axum::Router,
    checks: FakeChecks,
    audit: FakeAudit,
    owner: String,
    ops: String,
}

/// The check routes over two active stores and an archived one, all in the chain, with no groups. The
/// archived store and the second active one published Japan, the first Vietnam.
async fn app() -> App {
    let registry = FakeRegistry::default();
    let config_trees = FakeConfigTrees::default();
    for (seed, active, country) in [(11, true, "VN"), (12, true, "JP"), (13, false, "JP")] {
        let store = StoreId::new(Ulid::from_u128(seed));
        seed_store(&registry, tenant(), store, active);
        let layer = serde_json::json!({ "locale": { "country_code": country } });
        config_trees.seed_store_layer(tenant(), store, layer);
    }
    let (admin, checks, audit) = (
        provisioned_admin(),
        FakeChecks::default(),
        FakeAudit::default(),
    );
    let router = http::config_check_router(
        checks.clone(),
        registry,
        (FakeStoreGroups::default(), config_trees),
        admin.clone(),
        clock(),
        Arc::new(AuditSink::new(audit.clone())),
    );
    App {
        router,
        checks,
        audit,
        owner: role_session_cookie(&admin, AdminRole::Owner, "owner").await,
        ops: role_session_cookie(&admin, AdminRole::Ops, "ops").await,
    }
}

impl App {
    async fn start(
        &self,
        scope: &serde_json::Value,
        cookie: &str,
    ) -> (StatusCode, serde_json::Value) {
        let mut body = scope.clone();
        body["tenant_id"] = tenant().as_ulid().to_string().into();
        let request = post_with_cookie("/admin/config/checks", &body, cookie);
        let answer = self.router.clone().oneshot(request).await.expect("route");
        (answer.status(), json_body(answer).await)
    }

    async fn read(&self, uri: &str, cookie: &str) -> (StatusCode, serde_json::Value) {
        let join = if uri.contains('?') { '&' } else { '?' };
        let uri = format!(
            "/admin/config/checks{uri}{join}tenant_id={}",
            tenant().as_ulid()
        );
        let request = get_with_cookie(&uri, cookie);
        let answer = self.router.clone().oneshot(request).await.expect("route");
        (answer.status(), json_body(answer).await)
    }
}

#[tokio::test]
async fn a_check_of_the_chain_covers_its_active_stores_and_is_audited_once() {
    let app = app().await;
    let (_, none) = app.read("", &app.owner).await;
    assert!(none["check"].is_null(), "{none}");
    let (status, view) = app.start(&serde_json::json!({}), &app.owner).await;
    assert_eq!(status, StatusCode::CREATED, "{view}");
    assert_eq!(view["status"], "checking");
    assert_eq!(
        (&view["stores"], &view["stores_checked"]),
        (&9.into(), &8.into())
    );
    assert_eq!(
        (&view["changes"], &view["stores_changed"]),
        (&14.into(), &7.into())
    );
    // The order they are applied in, not the order they came in.
    assert_eq!(view["nodes"][0]["node"], "tax");
    let started = app.checks.started.lock().expect("lock").clone();
    let expected = [11, 12].map(|seed| StoreId::new(Ulid::from_u128(seed)));
    assert_eq!(
        started[0].stores, expected,
        "the archived store is left out"
    );
    assert_eq!(started[0].nodes.len(), 15);
    let trail = app.audit.entries.lock().expect("lock");
    assert_eq!(trail.len(), 1, "one entry for the decision");
    assert_eq!(trail[0].action, "config.check.start");
    assert_eq!(trail[0].entity_id, started[0].id);
}

#[tokio::test]
async fn a_second_check_is_refused_and_names_the_first_and_who_started_it() {
    let app = app().await;
    let (_, first) = app.start(&serde_json::json!({}), &app.owner).await;
    let (status, refused) = app.start(&serde_json::json!({}), &app.ops).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    let details = refused["error"]["details"].to_string();
    for named in [&first["check_id"], &first["started_by"]] {
        assert!(details.contains(named.as_str().expect("text")), "{details}");
    }
    assert_eq!(app.audit.entries.lock().expect("lock").len(), 1);
}

/// A price is not read by a role without revenue, so its node is in neither what that role checks nor
/// what it reads of somebody else's check.
#[tokio::test]
async fn a_node_withheld_from_a_role_is_not_compared_for_it_or_counted_to_it() {
    let app = app().await;
    let (status, view) = app.start(&serde_json::json!({}), &app.ops).await;
    assert_eq!(status, StatusCode::CREATED, "{view}");
    let nodes = app.checks.started.lock().expect("lock")[0].nodes.clone();
    assert!(!nodes.iter().any(|node| node == "menu"), "{nodes:?}");
    assert_eq!(nodes.len(), 14);
    for cookie in [&app.ops, &app.owner] {
        let (_, read) = app.read("", cookie).await;
        let counted = read["check"]["nodes"].as_array().expect("nodes").len();
        let (_, page) = app.read("/any/stores?node=menu", cookie).await;
        let listed = page["stores"].as_array().expect("stores").len();
        let expected = if *cookie == app.ops { (1, 0) } else { (2, 7) };
        assert_eq!((counted, listed), expected);
    }
}

#[tokio::test]
async fn a_scope_is_one_thing_and_holds_an_active_store() {
    let app = app().await;
    let id = |seed: u128| Ulid::from_u128(seed).to_string();
    for (scope, expected) in [
        (serde_json::json!({ "store_id": id(13) }), 422),
        (serde_json::json!({ "brand_id": id(9) }), 422),
        (serde_json::json!({ "group_id": id(9) }), 404),
        (serde_json::json!({ "country_code": "IN" }), 422),
        (serde_json::json!({ "store_id": "x" }), 400),
        (serde_json::json!({ "country_code": "VNM" }), 400),
        (
            serde_json::json!({ "country_code": "VN", "brand_id": id(9) }),
            400,
        ),
        (
            serde_json::json!({ "store_id": id(11), "brand_id": id(9) }),
            400,
        ),
    ] {
        let (status, body) = app.start(&scope, &app.owner).await;
        assert_eq!(status.as_u16(), expected, "{scope}: {body}");
    }
    let one = serde_json::json!({ "store_id": id(11) });
    let (status, view) = app.start(&one, &app.owner).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(view["store_id"], one["store_id"]);
    assert_eq!(app.checks.started.lock().expect("lock")[0].stores.len(), 1);
}

/// A country is the active stores whose published locale names it.
#[tokio::test]
async fn a_check_of_a_country_covers_the_active_stores_that_published_it() {
    let app = app().await;
    let japan = serde_json::json!({ "country_code": "jp" });
    let (status, view) = app.start(&japan, &app.owner).await;
    assert_eq!(status, StatusCode::CREATED, "{view}");
    assert_eq!(view["country_code"], "JP");
    assert!(view["store_id"].is_null() && view["brand_id"].is_null());
    let started = app.checks.started.lock().expect("lock").clone();
    assert_eq!(started[0].stores, [StoreId::new(Ulid::from_u128(12))]);
}

#[tokio::test]
async fn the_stores_under_a_node_come_a_page_at_a_time() {
    let app = app().await;
    let (_, first) = app
        .read("/any/stores?node=tax&page_size=5", &app.owner)
        .await;
    assert_eq!(first["stores"].as_array().expect("stores").len(), 5);
    let token = first["next_page_token"].as_str().expect("another page");
    let next = format!("/any/stores?node=tax&page_size=5&page_token={token}");
    let (_, last) = app.read(&next, &app.owner).await;
    assert_eq!(last["stores"].as_array().expect("stores").len(), 2);
    assert!(last["next_page_token"].is_null(), "{last}");
    for refused in [
        "page_size=0",
        "page_size=201",
        "page_size=x",
        "page_token=x",
    ] {
        let (status, _) = app
            .read(&format!("/any/stores?{refused}"), &app.owner)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    }
}
