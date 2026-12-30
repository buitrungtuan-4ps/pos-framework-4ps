// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order request a store holds open tells it that its configuration changed
//! ([ADR-0376](../../../../docs/adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)).
//!
//! On the paused clock and the shipped hold of twenty seconds, so how soon an answer came says what
//! ended the request: the wake at once, the fallback read at five seconds, the hold at twenty.

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use core::time::Duration;
use pos_cloud::auth::apikey::Scope;
use pos_cloud::relay::config_news::{ConfigNews, NEWS_SPACING, TreeHeads};
use pos_cloud::relay::{
    OrderQueueId, OrderQueueStore as _, QueuedOrderPayload, orders_sync_router,
};
use pos_cloud::wake::{RelayWake as _, SharedWake};
use pos_proto::ids::ConfigVersionId;
use pos_proto::ulid::Ulid;
use tokio::time::Instant;
use tower::ServiceExt as _;

use crate::{
    FakeConfigTrees, FakeKeys, FakeOrderQueue, NOW_MS, clock, get, issue_store_key, json_body,
    order_store, seed_versions, tenant,
};

const HEADER: &str = "pos-config-version-id";
const FALLBACK: Duration = Duration::from_secs(5);
const HOLD: Duration = Duration::from_secs(20);

struct Cell {
    app: Router,
    keys: FakeKeys,
    trees: FakeConfigTrees,
    queue: FakeOrderQueue,
    wake: SharedWake,
    token: String,
}

/// What one held request came to.
struct Answer {
    status: StatusCode,
    named: Option<String>,
    orders: usize,
    after: Duration,
}

/// One node over what every node shares, listening on its own `wake` alone.
fn node(
    keys: FakeKeys,
    trees: &FakeConfigTrees,
    queue: FakeOrderQueue,
    wake: SharedWake,
) -> Router {
    orders_sync_router(
        queue,
        keys,
        clock(),
        wake,
        ConfigNews::new(Arc::new(TreeHeads(trees.clone()))),
    )
}

/// A cloud whose store runs `versions` published versions and does not take orders through the relay.
fn cell(versions: usize) -> Cell {
    let trees = FakeConfigTrees::default();
    publish(&trees, versions);
    let keys = FakeKeys::default();
    let token = issue_store_key(&keys, tenant(), order_store(), &[Scope::RelayOrders]);
    let queue = FakeOrderQueue::new();
    let wake = SharedWake::new();
    Cell {
        app: node(keys.clone(), &trees, queue.clone(), wake.clone()),
        keys,
        trees,
        queue,
        wake,
        token,
    }
}

/// Leaves the store with `count` published versions, the relay switched off in each.
fn publish(trees: &FakeConfigTrees, count: usize) {
    let documents: Vec<(i64, serde_json::Value)> = (0_i64..)
        .take(count)
        .map(|n| {
            let document =
                serde_json::json!({ "order_relay": { "enabled": false }, "note": n.to_string() });
            (NOW_MS + n, document)
        })
        .collect();
    seed_versions(trees, tenant(), order_store(), &documents);
}

/// The id [`publish`] gives its `n`-th version, counted from one.
fn version(n: u64) -> String {
    let at = u64::try_from(NOW_MS).expect("after the epoch") + n - 1;
    ConfigVersionId::new(Ulid::from_parts(at, u128::from(n))).to_string()
}

impl Cell {
    /// Holds one order request, saying `told` when the store says anything.
    async fn hold(&self, told: Option<&str>) -> Answer {
        let query = told.map_or_else(String::new, |told| {
            format!("?told_config_version_id={told}")
        });
        self.hold_as(&self.app, &self.token, &query).await
    }

    /// One request to `node` with `token` and `query`.
    async fn hold_as(&self, node: &Router, token: &str, query: &str) -> Answer {
        let uri = format!("/sync/stores/{}/orders{query}", order_store());
        let started = Instant::now();
        let response = node
            .clone()
            .oneshot(get(&uri, Some(token)))
            .await
            .expect("route the pull");
        let after = started.elapsed();
        let status = response.status();
        let named = response
            .headers()
            .get(HEADER)
            .map(|value| value.to_str().expect("text").to_owned());
        let orders = json_body(response).await.as_array().map_or(0, Vec::len);
        Answer {
            status,
            named,
            orders,
            after,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_ends_the_held_request_at_once_though_the_store_takes_no_relayed_orders() {
    let cell = cell(1);
    let first = version(1);
    let changing = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        publish(&cell.trees, 2);
        cell.wake.queued(tenant(), order_store());
    };
    let (answer, ()) = tokio::join!(cell.hold(Some(&first)), changing);
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.named, Some(version(2)));
    assert_eq!(answer.orders, 0, "nothing to make, only something to pull");
    assert!(
        answer.after < Duration::from_millis(2_100),
        "the save ended the hold, not a timer: {:?}",
        answer.after
    );
}

#[tokio::test(start_paused = true)]
async fn a_change_made_between_two_requests_is_told_by_the_next_and_only_once() {
    let cell = cell(2);
    let answer = cell.hold(Some(&version(1))).await;
    assert_eq!(answer.named, Some(version(2)));
    assert!(
        answer.after < Duration::from_millis(100),
        "{:?}",
        answer.after
    );

    // Told of the newest, whatever it made of it: the request is held again.
    let answer = cell.hold(Some(&version(2))).await;
    assert_eq!(answer.named, Some(version(2)));
    assert!(answer.after >= HOLD, "{:?}", answer.after);

    // A store told of none is told of the one there is; a store with none is told so.
    let answer = cell.hold(Some("")).await;
    assert_eq!(answer.named, Some(version(2)));
    assert!(answer.after < Duration::from_millis(100));
    let answer = self::cell(0).hold(Some("")).await;
    assert_eq!(answer.named.as_deref(), Some(""));
    assert!(answer.after >= HOLD);
}

#[tokio::test(start_paused = true)]
async fn a_change_saved_by_another_node_is_told_at_the_fallback_read() {
    let cell = cell(1);
    // The other node: the same store of trees, queue and keys, and a wake of its own.
    let other = node(
        cell.keys.clone(),
        &cell.trees,
        cell.queue.clone(),
        SharedWake::new(),
    );
    let query = format!("?told_config_version_id={}", version(1));
    let changing = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        publish(&cell.trees, 2);
        cell.wake.queued(tenant(), order_store());
    };
    let (here, there, ()) = tokio::join!(
        cell.hold_as(&cell.app, &cell.token, &query),
        cell.hold_as(&other, &cell.token, &query),
        changing
    );
    assert_eq!(here.named, Some(version(2)));
    assert!(
        here.after < Duration::from_millis(1_100),
        "{:?}",
        here.after
    );
    assert_eq!(there.named, Some(version(2)));
    assert!(
        there.after >= FALLBACK && there.after < FALLBACK + Duration::from_millis(100),
        "{:?}",
        there.after
    );
}

#[tokio::test(start_paused = true)]
async fn a_key_without_relay_orders_is_refused_and_told_nothing() {
    let cell = cell(2);
    let poll_only = issue_store_key(&cell.keys, tenant(), order_store(), &[Scope::ReadConfig]);
    let query = format!("?told_config_version_id={}", version(1));
    let answer = cell.hold_as(&cell.app, &poll_only, &query).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(answer.named, None);
}

#[tokio::test(start_paused = true)]
async fn a_store_is_told_at_most_once_a_second_and_an_order_never_waits_for_that() {
    let cell = cell(2);
    let old = version(1);
    let first = cell.hold(Some(&old)).await;
    assert!(first.after < Duration::from_millis(100));
    // It goes on naming the old version: answered again, but not at once.
    let second = cell.hold(Some(&old)).await;
    assert_eq!(second.named, Some(version(2)));
    assert!(
        second.after + Duration::from_millis(10) >= NEWS_SPACING
            && second.after < NEWS_SPACING + Duration::from_millis(100),
        "{:?}",
        second.after
    );

    let payload: QueuedOrderPayload = serde_json::from_value(serde_json::json!({
        "external_reference": "held-1",
        "sales_channel": "SALES_CHANNEL_DELIVERY",
        "store_id": order_store().to_string(),
        "lines": [],
        "placed_at_ms": NOW_MS,
    }))
    .expect("a payload");
    cell.queue
        .enqueue(
            tenant(),
            OrderQueueId::new(Ulid::from_u128(9)),
            &payload,
            None,
        )
        .await
        .expect("queue an order");
    let third = cell.hold(Some(&old)).await;
    assert_eq!((third.orders, third.named), (1, Some(version(2))));
    assert!(
        third.after < Duration::from_millis(100),
        "{:?}",
        third.after
    );
}

#[tokio::test(start_paused = true)]
async fn a_store_that_says_nothing_is_told_nothing_and_a_wrong_id_is_refused() {
    let cell = cell(2);
    let answer = cell.hold(None).await;
    assert_eq!((answer.status, answer.named), (StatusCode::OK, None));
    assert!(answer.after >= HOLD, "{:?}", answer.after);
    assert_eq!(
        cell.hold(Some("not-a-version")).await.status,
        StatusCode::BAD_REQUEST
    );
}
