// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /v1/qr/menu` (ADR-0224 decision 1): a guest with a signed table token reads the store's QR
//! menu in their language, under the intake's guardrails, and reading it never spends the table's
//! order budget.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::StatusCode;
use pos_cloud::Cloud;
use pos_cloud::qr::{TableTokenSecret, mint_table_token};
use pos_cloud::qr_http::contact::StoreContact;
use pos_cloud::qr_http::limit::WindowCounterStore;
use pos_cloud::qr_http::{GuestServices, qr_router, qr_router_serving};
use pos_cloud::sold_out::{MemorySoldOut, SoldOutObserver};
use pos_contract_tests::fixtures;
use pos_fakes::vendors::known_menu_item;
use pos_fakes::{FakeIntake, FakeStore};
use pos_ports::dynamic::BoxFuture;
use pos_proto::events::{InventoryItemRestored, InventoryItemSoldOut};
use pos_proto::ids::{MenuItemId, StoreId, TenantId};
use tower::ServiceExt;

use crate::{
    FakeConfigTrees, NOW_MS, clock, get, json_body, order_store, post_json, qr_body, qr_table,
    seed_versions, tenant,
};

/// A store with QR ordering on, a per-table limit of `limit`, and a one-item QR menu.
fn store_trees(limit: u32) -> FakeConfigTrees {
    store_trees_reading(limit, None)
}

/// [`store_trees`], with `qr.guest_reads_per_window` set to `reads` when given (ADR-0316).
fn store_trees_reading(limit: u32, reads: Option<u32>) -> FakeConfigTrees {
    let trees = FakeConfigTrees::default();
    seed_versions(
        &trees,
        tenant(),
        order_store(),
        &[(NOW_MS, store_document(limit, reads))],
    );
    trees
}

/// The document [`store_trees_reading`] publishes.
fn store_document(limit: u32, reads: Option<u32>) -> serde_json::Value {
    let mut qr = serde_json::json!({ "per_table_limit": limit, "rate_window_secs": 60 });
    if let Some(reads) = reads {
        qr["guest_reads_per_window"] = serde_json::json!(reads);
    }
    serde_json::json!({
        "qr_ordering_enabled": true,
        "qr": qr,
        "locale": { "display_language": "vi" },
        "menu": { "channels": [{
            "sales_channel": "SALES_CHANNEL_QR",
            "catalog": { "items": [{
                "menu_item_id": "01HZ0000000000000000000001",
                "display_name": "Margherita",
                "display_name_translations": { "vi": "Bánh Margherita" },
                "unit_price": { "currency_code": "VND", "amount_minor": 189_000 },
                "tax_class_id": "01HZ00000000000000000000T1"
            }] }
        }] }
    })
}

/// A read of the menu in `lang` with `token` in the `pos-table-token` header (ADR-0324 decision 5).
fn read_menu(token: &str, lang: &str) -> axum::http::Request<axum::body::Body> {
    axum::http::Request::builder()
        .uri(format!("/v1/qr/menu?lang={lang}"))
        .header("pos-table-token", token)
        .body(axum::body::Body::empty())
        .expect("build the request")
}

#[tokio::test]
async fn a_guest_reads_the_qr_menu_with_a_signed_table_token() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let router = qr_router(secret, FakeIntake::new(), store_trees(10), clock());
    let response = router
        .oneshot(read_menu(&token, "vi"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["language"], "vi", "{body}");
    assert_eq!(body["items"][0]["name"], "Bánh Margherita", "{body}");
    assert_eq!(body["items"][0]["unit_price"]["amount_minor"], 189_000);
    assert!(body["items"][0].get("tax_class_id").is_none(), "{body}");
}

/// ADR-0328: the answer carries the QR plan's display categories from the published `layout`
/// node, and each dish's category, beside every field it carried before.
#[tokio::test]
async fn a_guest_reads_the_menus_categories_from_the_published_layout() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let mut document = store_document(10, None);
    document["layout"] = serde_json::json!({ "channels": [{
        "sales_channel": "SALES_CHANNEL_QR",
        "plan": { "categories": [
            { "display_category_id": "01HZ000000000000000000CA01", "name": "Fake pizza",
              "buttons": [{ "menu_item_id": "01HZ0000000000000000000001", "label": "Margherita" }] },
            { "display_category_id": "01HZ000000000000000000CA02", "name": "Fake empty",
              "buttons": [] }
        ] }
    }] });
    let trees = FakeConfigTrees::default();
    seed_versions(&trees, tenant(), order_store(), &[(NOW_MS, document)]);
    let response = qr_router(secret, FakeIntake::new(), trees, clock())
        .oneshot(read_menu(&token, "vi"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(
        body["categories"],
        serde_json::json!([{ "display_category_id": "01HZ000000000000000000CA01", "name": "Fake pizza" }]),
        "{body}"
    );
    assert_eq!(
        body["items"][0]["display_category_id"],
        "01HZ000000000000000000CA01"
    );
    // Additive: what the answer carried before is still there.
    for field in [
        "language",
        "languages",
        "items",
        "modifier_groups",
        "refresh_secs",
        "limits",
    ] {
        assert!(body.get(field).is_some(), "{field}: {body}");
    }
    assert_eq!(body["items"][0]["name"], "Bánh Margherita", "{body}");
}

/// A store that publishes no layout answers an empty list and no item category, so the page shows
/// one list.
#[tokio::test]
async fn a_store_with_no_layout_answers_no_categories() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let response = qr_router(secret, FakeIntake::new(), store_trees(10), clock())
        .oneshot(read_menu(&token, "en"))
        .await
        .expect("route the menu read");
    let body = json_body(response).await;
    assert_eq!(body["categories"], serde_json::json!([]), "{body}");
    assert!(
        body["items"][0].get("display_category_id").is_none(),
        "{body}"
    );
}

#[tokio::test]
async fn a_forged_token_or_a_store_without_qr_ordering_reads_nothing() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let forged = mint_table_token(
        &TableTokenSecret::new("another-secret"),
        tenant(),
        order_store(),
        qr_table(),
    );
    let response = qr_router(secret.clone(), FakeIntake::new(), store_trees(10), clock())
        .oneshot(read_menu(&forged, "en"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = json_body(response).await;
    assert!(body.get("items").is_none(), "{body}");

    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let off = FakeConfigTrees::default();
    seed_versions(
        &off,
        tenant(),
        order_store(),
        &[(NOW_MS, serde_json::json!({ "qr_ordering_enabled": false }))],
    );
    let response = qr_router(secret, FakeIntake::new(), off, clock())
        .oneshot(read_menu(&token, "en"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn menu_reads_are_rate_limited_apart_from_the_tables_orders() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    // Reads count against `guest_reads_per_window`, not the order limit of 1 (ADR-0316 decision 5).
    let router = qr_router(
        secret,
        FakeIntake::new(),
        store_trees_reading(1, Some(2)),
        clock(),
    );
    for _ in 0..2 {
        let response = router
            .clone()
            .oneshot(read_menu(&token, "en"))
            .await
            .expect("route the menu read");
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = router
        .clone()
        .oneshot(read_menu(&token, "en"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait = |response: &axum::response::Response| -> Option<u64> {
        let value = response.headers().get("retry-after")?;
        value.to_str().ok()?.parse().ok()
    };
    // The clock stands still, so the whole window of 60 s is left: room again the second after it.
    assert_eq!(wait(&response), Some(61));

    // The table's order budget is untouched by its reads.
    let (known, _price) = known_menu_item();
    let response = router
        .clone()
        .oneshot(post_json(
            "/v1/qr/orders",
            &qr_body(&token, "qr-after-reads", known),
        ))
        .await
        .expect("route the QR order");
    assert_eq!(response.status(), StatusCode::CREATED);

    // The order limit is 1: the next order is told when to come back too.
    let response = router
        .oneshot(post_json(
            "/v1/qr/orders",
            &qr_body(&token, "qr-after-limit", known),
        ))
        .await
        .expect("route the QR order");
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(wait(&response), Some(61));
}

/// A store that never set `guest_reads_per_window` reads its default, well past an order limit of 1,
/// and the answer tells the page how often to re-read (ADR-0316 decisions 4 and 5; the default is
/// ADR-0319's 10 seconds).
#[tokio::test]
async fn a_re_reading_page_is_not_held_to_the_order_limit() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let router = qr_router(secret, FakeIntake::new(), store_trees(1), clock());
    for _ in 0..5 {
        let response = router
            .clone()
            .oneshot(read_menu(&token, "en"))
            .await
            .expect("route the menu read");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(json_body(response).await["refresh_secs"], 10);
    }
}

#[tokio::test]
async fn the_guest_page_is_served_with_a_policy_that_runs_only_its_own_script() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let router = qr_router(secret, FakeIntake::new(), store_trees(10), clock());
    for (uri, kind) in [
        ("/qr/", "text/html"),
        ("/qr/app.js", "text/javascript"),
        ("/qr/menu.js", "text/javascript"),
        ("/qr/style.css", "text/css"),
        ("/qr/i18n/vi.json", "application/json"),
        ("/qr/i18n/ja.json", "application/json"),
    ] {
        let response = router
            .clone()
            .oneshot(get(uri, None))
            .await
            .expect("route the page");
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        assert!(header("content-type").starts_with(kind), "{uri}");
        assert!(
            header("content-security-policy").contains("script-src 'self'"),
            "{uri}"
        );
        assert_eq!(header("referrer-policy"), "no-referrer", "{uri}");
        assert_eq!(header("x-content-type-options"), "nosniff", "{uri}");
    }
    for uri in ["/qr/i18n/fr.json", "/qr/i18n/..%2Fapp.js"] {
        let response = router
            .clone()
            .oneshot(get(uri, None))
            .await
            .expect("route the page");
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn a_guest_order_is_refused_unless_it_is_shaped_as_the_page_sends_it() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let (known, _price) = known_menu_item();
    let router = qr_router(secret, FakeIntake::new(), store_trees(100), clock());
    let line = |quantity: i64| serde_json::json!({ "menu_item_id": known.to_string(), "quantity_milli": quantity });
    let order = |lines: Vec<serde_json::Value>| {
        serde_json::json!({
            "table_token": token,
            "external_reference": "qr-shape",
            "lines": lines,
            "placed_at_ms": NOW_MS,
        })
    };
    let mut noted = line(1_000);
    noted["note"] = serde_json::json!("call me on my phone");
    for body in [
        order(Vec::new()),
        order(vec![line(1_000); 31]),
        order(vec![line(1_500)]),
        order(vec![line(100_000)]),
        // ADR-0324 decision 3: the bound the menu answer publishes as `max_line_quantity`.
        order(vec![line(21_000)]),
        order(vec![noted]),
    ] {
        let response = router
            .clone()
            .oneshot(post_json("/v1/qr/orders", &body))
            .await
            .expect("route the QR order");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
    }
    let response = router
        .oneshot(post_json("/v1/qr/orders", &order(vec![line(20_000)])))
        .await
        .expect("route the QR order");
    assert_eq!(response.status(), StatusCode::CREATED);
}

/// ADR-0324 decisions 3 and 5: the token rides a header and is never read from the address, and
/// the answer says what the intake bounds and how the store writes its money.
#[tokio::test]
async fn the_menu_reads_the_token_from_its_header_and_says_the_limits_and_the_format() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let forged = mint_table_token(
        &TableTokenSecret::new("another-secret"),
        tenant(),
        order_store(),
        qr_table(),
    );
    let mut document = store_document(10, None);
    document["locale"]["currency_exponent"] = serde_json::json!(0);
    document["locale"]["number_format"] = serde_json::json!({
        "decimal_separator": ",", "group_separator": ".", "digits_per_group": 3,
        "currency_symbol": "₫", "symbol_position": "SYMBOL_POSITION_AFTER"
    });
    let trees = FakeConfigTrees::default();
    seed_versions(&trees, tenant(), order_store(), &[(NOW_MS, document)]);
    let router = qr_router(secret, FakeIntake::new(), trees, clock());

    let response = router
        .clone()
        .oneshot(read_menu(&token, "vi"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["vary"], "pos-table-token");
    let body = json_body(response).await;
    assert_eq!(
        body["limits"],
        serde_json::json!({ "max_lines": 30, "max_line_quantity": 20 })
    );
    assert_eq!(body["currency_exponent"], 0, "{body}");
    // Passed through whole: a field the format gains reaches the page with no change here.
    assert_eq!(body["number_format"]["group_separator"], ".", "{body}");
    assert_eq!(body["number_format"]["currency_symbol"], "₫", "{body}");

    let response = router
        .clone()
        .oneshot(read_menu(&forged, "vi"))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()["vary"], "pos-table-token");
    // A token in the address is ignored: an address is logged (ADR-0352).
    let response = router
        .oneshot(get(
            &format!("/v1/qr/menu?table_token={token}&lang=vi"),
            None,
        ))
        .await
        .expect("route the menu read");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

/// ADR-0280 rule 3: after `pos-cloud keys rotate table-token`, a code printed under the old secret
/// still reads the menu until the overlap ends, and is refused after it.
#[tokio::test]
async fn a_code_signed_before_a_rotation_works_until_the_overlap_ends() {
    use pos_cloud::qr_http::{PreviousTableSecret, qr_router_rotating};

    let old = TableTokenSecret::new("throwaway-old-table-secret");
    let new = TableTokenSecret::new("throwaway-new-table-secret");
    let printed = mint_table_token(&old, tenant(), order_store(), qr_table());
    let reprinted = mint_table_token(&new, tenant(), order_store(), qr_table());
    let router = |until_time| {
        qr_router_rotating(
            new.clone(),
            Some(PreviousTableSecret {
                secret: old.clone(),
                until_time,
            }),
            FakeIntake::new(),
            store_trees(10),
            clock(),
        )
    };
    for (token, until_time, expected) in [
        (&printed, NOW_MS + 1, StatusCode::OK),
        (&reprinted, NOW_MS + 1, StatusCode::OK),
        (&printed, NOW_MS, StatusCode::FORBIDDEN),
        (&reprinted, NOW_MS, StatusCode::OK),
    ] {
        let response = router(until_time)
            .oneshot(read_menu(token, "en"))
            .await
            .expect("route the menu read");
        assert_eq!(response.status(), expected, "overlap until {until_time}");
    }
}

/// ADR-0316 decision 1: a dish the till 86es reaches the guest's menu through ingest, and comes back
/// when the till restores it, whichever replica answers the read (they share the store).
#[tokio::test]
async fn a_dish_sold_out_at_the_till_is_unavailable_on_the_guest_menu() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let marks = Arc::new(MemorySoldOut::new());
    let cloud = Cloud::new(FakeStore::new())
        .with_observer(Arc::new(SoldOutObserver::new(Arc::clone(&marks))));
    let replica = || {
        qr_router_serving(
            secret.clone(),
            None,
            FakeIntake::new(),
            store_trees(10),
            clock(),
            GuestServices {
                sold_out: marks.clone(),
                ..GuestServices::default()
            },
        )
    };
    let item: MenuItemId = "01HZ0000000000000000000001".parse().expect("an id");
    let event = |seed, sold_out: bool| {
        let mut event = if sold_out {
            fixtures::envelope(
                order_store(),
                seed,
                &InventoryItemSoldOut {
                    menu_item_id: item,
                    automatic: false,
                },
            )
        } else {
            fixtures::envelope(
                order_store(),
                seed,
                &InventoryItemRestored { menu_item_id: item },
            )
        };
        event.tenant_id = tenant();
        event
    };
    let available = |router: axum::Router| {
        let read = read_menu(&token, "en");
        async move {
            let response = router.oneshot(read).await.expect("route the menu read");
            assert_eq!(response.status(), StatusCode::OK);
            json_body(response).await["items"][0]["available"].clone()
        }
    };
    assert_eq!(available(replica()).await, true);
    cloud.ingest(&[event(1, true)]).await.expect("ingest");
    assert_eq!(
        available(replica()).await,
        false,
        "a second replica reads it too"
    );
    cloud.ingest(&[event(2, false)]).await.expect("ingest");
    assert_eq!(available(replica()).await, true);
}

/// `request` carrying `If-None-Match: tag`.
fn if_none_match(
    mut request: axum::http::Request<axum::body::Body>,
    tag: &str,
) -> axum::http::Request<axum::body::Body> {
    request.headers_mut().insert(
        axum::http::header::IF_NONE_MATCH,
        axum::http::HeaderValue::from_str(tag).expect("a tag is a header value"),
    );
    request
}

/// The `ETag` a response carries.
fn tag_of(response: &axum::response::Response) -> String {
    response
        .headers()
        .get(axum::http::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .expect("an ETag")
        .to_owned()
}

/// ADR-0316 decisions 3 and 6: an unchanged menu, and an unchanged page file, is answered `304`
/// with no body, and a menu the till changed is answered in full under a new tag.
#[tokio::test]
async fn an_unchanged_menu_or_page_file_is_revalidated_not_sent_again() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let marks = Arc::new(MemorySoldOut::new());
    let router = qr_router_serving(
        secret,
        None,
        FakeIntake::new(),
        store_trees(10),
        clock(),
        GuestServices {
            sold_out: marks.clone(),
            ..GuestServices::default()
        },
    );
    let first = router
        .clone()
        .oneshot(read_menu(&token, "en"))
        .await
        .expect("route");
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()["cache-control"], "private, no-cache");
    let tag = tag_of(&first);
    let again = router
        .clone()
        .oneshot(if_none_match(read_menu(&token, "en"), &tag))
        .await
        .expect("route");
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(tag_of(&again), tag);
    let body = axum::body::to_bytes(again.into_body(), 1_024)
        .await
        .expect("read the body");
    assert!(body.is_empty(), "a 304 carries no body");

    let cloud = Cloud::new(FakeStore::new()).with_observer(Arc::new(SoldOutObserver::new(marks)));
    let mut event = fixtures::envelope(
        order_store(),
        1,
        &InventoryItemSoldOut {
            menu_item_id: "01HZ0000000000000000000001".parse().expect("an id"),
            automatic: false,
        },
    );
    event.tenant_id = tenant();
    cloud.ingest(&[event]).await.expect("ingest");
    let changed = router
        .clone()
        .oneshot(if_none_match(read_menu(&token, "en"), &tag))
        .await
        .expect("route");
    assert_eq!(
        changed.status(),
        StatusCode::OK,
        "the till changed the menu"
    );
    assert_ne!(tag_of(&changed), tag);

    let page = router
        .clone()
        .oneshot(get("/qr/app.js", None))
        .await
        .expect("route");
    let page_tag = tag_of(&page);
    let page_again = router
        .oneshot(if_none_match(get("/qr/app.js", None), &page_tag))
        .await
        .expect("route");
    assert_eq!(page_again.status(), StatusCode::NOT_MODIFIED);
    assert!(
        page_again.headers()["content-security-policy"]
            .to_str()
            .is_ok_and(|policy| policy.contains("script-src 'self'"))
    );
}

/// ADR-0317 decision 6: two replicas sharing the table counters refuse a table's third order when
/// its limit is two, whichever replica each order reaches; a replica on its own counters would not.
#[tokio::test]
async fn replicas_sharing_the_counters_hold_a_table_to_one_limit() {
    use pos_cloud::qr_http::limit::{MemoryWindowCounters, SharedLimits};

    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let counters = Arc::new(MemoryWindowCounters::default());
    let replica = || {
        qr_router_serving(
            secret.clone(),
            None,
            FakeIntake::new(),
            store_trees(2),
            clock(),
            GuestServices {
                table_limits: Arc::new(SharedLimits::new(counters.clone())),
                ..GuestServices::default()
            },
        )
    };
    let (known, _price) = known_menu_item();
    let mut statuses = Vec::new();
    for (n, router) in [replica(), replica(), replica()].into_iter().enumerate() {
        let response = router
            .oneshot(post_json(
                "/v1/qr/orders",
                &qr_body(&token, &format!("qr-replica-{n}"), known),
            ))
            .await
            .expect("route the QR order");
        statuses.push(response.status());
    }
    assert_eq!(
        statuses,
        [
            StatusCode::CREATED,
            StatusCode::CREATED,
            StatusCode::TOO_MANY_REQUESTS
        ]
    );
}

/// Shared counters whose first readers wait for each other, so every request has read before any is
/// counted. A refused one reads again, for when to come back, and waits for nobody.
#[derive(Debug)]
struct ReadTogether {
    counters: pos_cloud::qr_http::limit::MemoryWindowCounters,
    readers: tokio::sync::Barrier,
    /// How many of those first reads are still to come.
    first: AtomicUsize,
}

impl WindowCounterStore for ReadTogether {
    fn read<'a>(
        &'a self,
        key: &'a pos_cloud::qr_http::limit::TableBudget,
    ) -> BoxFuture<'a, Result<Option<pos_cloud::qr_http::limit::WindowCounts>, String>> {
        Box::pin(async move {
            let row = self.counters.read(key).await;
            let first = self
                .first
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                });
            if first.is_ok() {
                self.readers.wait().await;
            }
            row
        })
    }

    fn take<'a>(
        &'a self,
        key: &'a pos_cloud::qr_http::limit::TableBudget,
        now_ms: i64,
        window_ms: i64,
        limit: u32,
    ) -> BoxFuture<'a, Result<bool, String>> {
        self.counters.take(key, now_ms, window_ms, limit)
    }
}

/// Orders sent together from one table share its limit: two are taken, and the rest are refused.
#[tokio::test]
async fn orders_sent_together_share_the_tables_limit() {
    use pos_cloud::qr_http::limit::{MemoryWindowCounters, SharedLimits};

    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let router = qr_router_serving(
        secret,
        None,
        FakeIntake::new(),
        store_trees(2),
        clock(),
        GuestServices {
            table_limits: Arc::new(SharedLimits::new(ReadTogether {
                counters: MemoryWindowCounters::default(),
                readers: tokio::sync::Barrier::new(4),
                first: 4.into(),
            })),
            ..GuestServices::default()
        },
    );
    let (known, _price) = known_menu_item();
    let mut sent = tokio::task::JoinSet::new();
    for n in 0..4 {
        let body = qr_body(&token, &format!("qr-together-{n}"), known);
        let order = router.clone().oneshot(post_json("/v1/qr/orders", &body));
        sent.spawn(async move { order.await.expect("route the QR order").status() });
    }
    let mut statuses = sent.join_all().await;
    statuses.sort_unstable();
    assert_eq!(
        statuses,
        [
            StatusCode::CREATED,
            StatusCode::CREATED,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::TOO_MANY_REQUESTS
        ]
    );
}

/// When the order store was last in contact, as the test says.
#[derive(Debug)]
struct LastSeen(Result<Option<i64>, String>);

impl StoreContact for LastSeen {
    fn last_seen_ms(
        &self,
        _tenant: TenantId,
        _store: StoreId,
    ) -> BoxFuture<'_, Result<Option<i64>, String>> {
        Box::pin(async { self.0.clone() })
    }
}

/// ADR-0348 decision 1: a store out of contact takes no guest order and shows no menu, so nothing is
/// queued for it; `0` turns that off, and a contact that cannot be read lets the guest through.
#[tokio::test]
async fn a_silent_store_refuses_its_guests() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let (known, _price) = known_menu_item();
    let minutes_ago = |minutes: i64| Ok(Some(NOW_MS - minutes * 60_000));
    for (seen, after, order, menu) in [
        (minutes_ago(3), None, StatusCode::CREATED, StatusCode::OK),
        (
            minutes_ago(4),
            None,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            Ok(None),
            None,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            minutes_ago(4),
            Some(600),
            StatusCode::CREATED,
            StatusCode::OK,
        ),
        (Ok(None), Some(0), StatusCode::CREATED, StatusCode::OK),
        (
            Err("down".to_owned()),
            None,
            StatusCode::CREATED,
            StatusCode::OK,
        ),
    ] {
        let mut document = store_document(10, None);
        if let Some(after) = after {
            document["qr"]["offline_after_secs"] = serde_json::json!(after);
        }
        let trees = FakeConfigTrees::default();
        seed_versions(&trees, tenant(), order_store(), &[(NOW_MS, document)]);
        let intake = FakeIntake::new();
        let case = format!("{seen:?} {after:?}");
        let router = qr_router_serving(
            secret.clone(),
            None,
            intake.clone(),
            trees,
            clock(),
            GuestServices {
                contact: Arc::new(LastSeen(seen)),
                ..GuestServices::default()
            },
        );
        let sent = router
            .clone()
            .oneshot(post_json(
                "/v1/qr/orders",
                &qr_body(&token, "qr-silent", known),
            ))
            .await
            .expect("route the QR order");
        assert_eq!(sent.status(), order, "{case}");
        let read = router
            .oneshot(read_menu(&token, "vi"))
            .await
            .expect("route the menu read");
        assert_eq!(read.status(), menu, "{case}");
    }
}

/// A read of a menu the cloud already holds loads no configuration, and a new version is seen at once. A load
/// is detected by the fake's interposed publish, which lands on the next load and nothing else.
#[tokio::test]
async fn a_menu_read_again_loads_no_configuration_until_the_store_publishes() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let trees = store_trees(10);
    let router = qr_router(secret, FakeIntake::new(), trees.clone(), clock());
    let read = || {
        let (router, read) = (router.clone(), read_menu(&token, "vi"));
        async move { json_body(router.oneshot(read).await.expect("route")).await }
    };
    let first = read().await;
    assert_eq!(first["items"][0]["unit_price"]["amount_minor"], 189_000);

    let waiting = || trees.interpose.lock().expect("lock").is_some();
    *trees.interpose.lock().expect("lock") =
        Some(("fleet_update".to_owned(), serde_json::json!({})));
    assert_eq!(read().await, first);
    assert!(waiting(), "nothing was loaded for the second read");

    let mut dearer = store_document(10, None);
    dearer["menu"]["channels"][0]["catalog"]["items"][0]["unit_price"]["amount_minor"] =
        serde_json::json!(199_000);
    let versions = [(NOW_MS, store_document(10, None)), (NOW_MS + 1, dearer)];
    seed_versions(&trees, tenant(), order_store(), &versions);
    let after = read().await;
    assert_eq!(after["items"][0]["unit_price"]["amount_minor"], 199_000);
    assert!(!waiting(), "the new version was loaded");
}
