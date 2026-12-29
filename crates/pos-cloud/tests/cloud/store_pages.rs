// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store and fleet lists, a page at a time (ADR-0098).

use axum::http::StatusCode;
use pos_cloud::lease::StorePlacement;
use pos_cloud::registry::{RegistryStore as _, StoreRecord};
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeFleet, FakeRegistry, admin_cookie, fleet_app, get_with_cookie, json_body,
    provisioned_admin, registry_app, store_in_handover, tenant,
};

const STORES: u32 = 30;

fn store(index: u32) -> StoreId {
    StoreId::new(Ulid::from_u128(u128::from(index) + 1))
}

fn names(body: &serde_json::Value) -> Vec<&str> {
    let rows = body["items"].as_array().expect("a page");
    rows.iter().filter_map(|row| row["name"].as_str()).collect()
}

/// `path` read by one signed-in admin, with `query` after the tenant.
struct Reader {
    router: axum::Router,
    cookie: String,
    path: &'static str,
}

impl Reader {
    async fn signed_in(router: axum::Router, path: &'static str) -> Self {
        let cookie = admin_cookie(&router).await;
        Self {
            router,
            cookie,
            path,
        }
    }

    async fn read(&self, query: &str) -> (StatusCode, serde_json::Value) {
        let uri = format!("{}?tenant_id={}{query}", self.path, tenant());
        let answer = self
            .router
            .clone()
            .oneshot(get_with_cookie(&uri, &self.cookie))
            .await
            .expect("route a list");
        (answer.status(), json_body(answer).await)
    }
}

/// What both lists promise: a page is a page, a search counts what it matched, a refusal names the
/// field, and a caller naming no limit still gets every row.
async fn holds_the_paged_contract(list: &Reader) {
    let (status, body) = list.read("&limit=12&offset=24").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], STORES);
    assert_eq!(names(&body).len(), 6, "the last page is short");

    let (_, found) = list.read("&limit=12&q=STORE%2007").await;
    assert_eq!(
        (found["total"].clone(), names(&found)),
        (1.into(), vec!["Store 07"])
    );

    for (query, field) in [
        ("limit=0", "limit"),
        ("limit=501", "limit"),
        ("offset=1", "offset"),
        ("q=a", "q"),
        ("sort=name", "sort"),
        ("limit=5&sort=price", "sort"),
        ("limit=5&order=up", "order"),
    ] {
        let (status, body) = list.read(&format!("&{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert!(
            body.to_string().contains(&format!("\"{field}\"")),
            "{query}: {body}"
        );
    }

    let (_, every) = list.read("").await;
    assert_eq!(every.as_array().expect("an array").len(), STORES as usize);
}

#[tokio::test]
async fn the_store_list_answers_a_page() {
    let registry = FakeRegistry::default();
    for index in 0..STORES {
        let record = StoreRecord {
            store_id: store(index),
            tenant_id: tenant(),
            brand_id: None,
            name: format!("Store {index:02}"),
            status: pos_cloud::registry::EntityStatus::Active,
        };
        registry.create_store(&record).await.expect("a store");
    }
    let list =
        Reader::signed_in(registry_app(provisioned_admin(), registry), "/admin/stores").await;
    holds_the_paged_contract(&list).await;

    let (_, bottom) = list.read("&limit=2&sort=name&order=desc").await;
    assert_eq!(names(&bottom), ["Store 29", "Store 28"]);
    assert!(
        bottom["items"][0]["etag"].is_string(),
        "a row can still be edited"
    );
}

#[tokio::test]
async fn the_fleet_answers_a_page() {
    let mut fleet = FakeFleet::default();
    for index in 0..STORES {
        let mut row = store_in_handover(store(index), None, None, None);
        row.edge_placement = StorePlacement::NeverIssued;
        row.name = format!("Store {index:02}");
        row.relay_backlog = u64::from(index % 7);
        fleet = fleet.with_row(tenant(), row);
    }
    let list = Reader::signed_in(fleet_app(provisioned_admin(), fleet), "/admin/fleet").await;
    holds_the_paged_contract(&list).await;

    let (_, busiest) = list.read("&limit=1&sort=backlog&order=desc").await;
    assert_eq!(busiest["items"][0]["relay_backlog"], 6);
    assert!(
        busiest["items"][0]["online"].is_boolean(),
        "a page's rows are the list's rows"
    );
}
