// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The public order intake, `POST /v1/orders` (ADR-0056).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use pos_cloud::auth::apikey::Scope;
use pos_cloud::auth::rate_limit::SlidingRateLimiter;
use pos_cloud::orders::{StoreDirectory, orders_router};
use pos_cloud::{Cloud, http};
use pos_fakes::vendors::{known_menu_item, unknown_menu_item};
use pos_fakes::{FakeIntake, FakeStore};
use pos_ports::PortError;
use pos_proto::ids::{MenuItemId, StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    FakeKeys, FakeRollups, NOW_MS, app, clock, get, issue_key, issue_store_key, json_body,
    post_json, post_json_bearer, store_id, tenant,
};

/// A store directory that reports a fixed owner for every store, so a test can make the request's
/// store belong to the caller's tenant, to another tenant, or to no store at all.
#[derive(Clone)]
pub(crate) struct FakeDirectory {
    pub(crate) owner: Option<TenantId>,
}

impl StoreDirectory for FakeDirectory {
    async fn tenant_of(&self, _store_id: StoreId) -> Result<Option<TenantId>, PortError> {
        Ok(self.owner)
    }
}

/// The store every order test targets.
pub(crate) fn order_store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x5_709E))
}

/// Builds the intake router over a fresh fake intake and a directory that says `owner` owns the
/// store, plus the `keys` a test issued a token into.
pub(crate) fn orders_app(keys: FakeKeys, owner: Option<TenantId>) -> axum::Router {
    orders_app_limited(keys, owner, generous_intake_limit())
}

/// The same intake router with a caller-chosen limiter, so a test can make the `/v1/orders` budget
/// small enough to reach (roadmap **Q5**).
pub(crate) fn orders_app_limited(
    keys: FakeKeys,
    owner: Option<TenantId>,
    limiter: SlidingRateLimiter,
) -> axum::Router {
    orders_router(
        FakeIntake::new(),
        keys,
        clock(),
        FakeDirectory { owner },
        limiter,
    )
}

/// A limit no ordinary test can reach, so every test that is not *about* throttling is unaffected by
/// it — the same reason the production default sits far above a real integrator's rate.
pub(crate) fn generous_intake_limit() -> SlidingRateLimiter {
    SlidingRateLimiter::new(1_000, 60)
}

/// A one-line order body naming `menu_item` on the public-API channel.
pub(crate) fn order_body(
    reference: &str,
    menu_item: MenuItemId,
    quoted: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut line = serde_json::json!({
        "menu_item_id": menu_item.to_string(),
        "quantity_milli": 1000,
    });
    if let Some(quoted) = quoted {
        line["quoted_unit_price"] = quoted;
    }
    serde_json::json!({
        "external_reference": reference,
        "sales_channel": "SALES_CHANNEL_API",
        "store_id": order_store().to_string(),
        "lines": [line],
        "placed_at_ms": NOW_MS,
    })
}

#[tokio::test]
async fn orders_submit_accepts_and_creates() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();
    let response = orders_app(keys, Some(tenant()))
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("api-1", known, None),
            &token,
        ))
        .await
        .expect("route the order");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["created"].as_bool(), Some(true));
    assert!(value["order_id"].as_str().is_some(), "an id was assigned");
}

/// The `/sync/*` budget (roadmap **Q5**), which nothing bounded before.
///
/// A wedged store — the "`403` on every poll, every five seconds" shape the fork checklist already
/// documents — cost the cloud a key lookup and a database round trip per iteration, forever, with no
/// ceiling. The layer refuses before authentication, so a hostile or broken box costs a header
/// comparison instead.
#[tokio::test]
async fn the_sync_surface_is_refused_once_the_connection_is_over_its_budget() {
    let keys = FakeKeys::default();
    let token = issue_store_key(&keys, tenant(), store_id(), &[Scope::ReadConfig]);
    let state =
        app(Cloud::new(FakeStore::new()), FakeRollups::default(), keys).with_sync_rate_limit(1, 60);
    let throttle = state.sync_throttle();
    let router = http::router(state).layer(axum::middleware::from_fn_with_state(
        throttle,
        http::throttle_sync,
    ));
    let uri = format!("/sync/stores/{}/config", store_id().as_ulid());

    // The first pull is served — whatever it answers, it is not a refusal from the limiter.
    let first = router
        .clone()
        .oneshot(get(&uri, Some(&token)))
        .await
        .expect("route the first pull");
    assert_ne!(first.status(), StatusCode::TOO_MANY_REQUESTS);

    let second = router
        .clone()
        .oneshot(get(&uri, Some(&token)))
        .await
        .expect("route the second pull");
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(second.headers().contains_key("retry-after"));

    // And the layer is a prefix check, not a global one: the console is on its own budget, so a
    // store hammering `/sync` must not lock an admin out of `/admin`.
    let console = router
        .oneshot(get("/admin/login", None))
        .await
        .expect("route the console request");
    assert_ne!(
        console.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "the /sync budget must not spend the console's"
    );
}

/// Vendor webhooks are throttled per client address before any signature is checked (ADR-0283
/// decision 3, finding V1): one address over its budget is refused, another is not, so a prober
/// spends only its own share.
#[tokio::test]
async fn vendor_webhooks_are_throttled_per_client_address_before_the_signature() {
    let state = app(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
    );
    let throttle = state.sync_throttle();
    let router = http::router(state).layer(axum::middleware::from_fn_with_state(
        throttle,
        http::throttle_sync,
    ));
    let from = |address: &str| {
        Request::builder()
            .method("POST")
            .uri("/connectors/01J0000000000000000000TNT1/01J0000000000000000000CNN1/orders")
            .header("x-forwarded-for", address)
            .body(Body::empty())
            .expect("a request")
    };
    let mut refused = None;
    for attempt in 0..=100 {
        let answer = router
            .clone()
            .oneshot(from("203.0.113.9"))
            .await
            .expect("route the webhook");
        if answer.status() == StatusCode::TOO_MANY_REQUESTS {
            refused = Some(attempt);
            break;
        }
    }
    assert_eq!(refused, Some(100), "the 101st in one second is refused");
    let elsewhere = router
        .oneshot(from("198.51.100.4"))
        .await
        .expect("route the other address");
    assert_ne!(
        elsewhere.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "one address's flood must not spend another's budget"
    );
}

/// The `/v1/orders` budget (roadmap **Q5**), which nothing bounded before.
///
/// One tenant could hold the intake open indefinitely: every call authenticated, resolved the store
/// through the directory and reached the relay's queue, so a marketplace stuck in a retry loop cost
/// the cloud that work per iteration and consumed the capacity every other integrator needed. A
/// limit of one makes the second call the refusal.
#[tokio::test]
async fn orders_submit_is_refused_once_the_tenant_is_over_its_budget() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();
    let router = orders_app_limited(keys, Some(tenant()), SlidingRateLimiter::new(1, 60));

    let first = router
        .clone()
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("throttle-1", known, None),
            &token,
        ))
        .await
        .expect("route the first submit");
    assert_eq!(first.status(), StatusCode::CREATED);

    // A *different* external reference, so this is a second real order rather than an idempotent
    // repeat — the budget is what refuses it, not the ledger.
    let second = router
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("throttle-2", known, None),
            &token,
        ))
        .await
        .expect("route the second submit");
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        second.headers().contains_key("retry-after"),
        "a refusal tells the caller how long to hold off, or it will just retry immediately"
    );
}

/// The look-up spends from the same budget as the submit.
///
/// It is the path a caller retries when a submit times out, so exempting it would leave the loop
/// that most needs bounding unbounded — a caller polling "did my order land?" forever.
#[tokio::test]
async fn the_order_look_up_spends_the_same_budget_as_the_submit() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();
    let router = orders_app_limited(keys, Some(tenant()), SlidingRateLimiter::new(1, 60));

    let submitted = router
        .clone()
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("throttle-3", known, None),
            &token,
        ))
        .await
        .expect("route the submit");
    assert_eq!(submitted.status(), StatusCode::CREATED);

    let looked_up = router
        .oneshot(get(
            &format!(
                "/v1/orders?store_id={}&sales_channel=SALES_CHANNEL_API&external_reference=throttle-3",
                order_store().as_ulid()
            ),
            Some(&token),
        ))
        .await
        .expect("route the look-up");
    assert_eq!(looked_up.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn orders_submit_is_idempotent() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();
    let body = order_body("api-dup", known, None);
    // One router, cloned across two calls, so both submits reach the same fake intake state.
    let router = orders_app(keys, Some(tenant()));
    let first = router
        .clone()
        .oneshot(post_json_bearer("/v1/orders", &body, &token))
        .await
        .expect("route the first submit");
    assert_eq!(first.status(), StatusCode::CREATED);
    let second = router
        .oneshot(post_json_bearer("/v1/orders", &body, &token))
        .await
        .expect("route the repeat");
    assert_eq!(
        second.status(),
        StatusCode::OK,
        "a repeat is not created anew"
    );
    let bytes = second.into_body().collect().await.expect("body").to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["created"].as_bool(), Some(false));
}

#[tokio::test]
async fn orders_unknown_item_is_bad_request() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let response = orders_app(keys, Some(tenant()))
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("api-x", unknown_menu_item(), None),
            &token,
        ))
        .await
        .expect("route the unknown-item order");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn orders_for_another_tenants_store_is_not_found() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();
    // The store belongs to a different tenant: a generic 404, no oracle.
    let other = TenantId::new(Ulid::from_u128(0xB0B));
    let response = orders_app(keys, Some(other))
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("api-2", known, None),
            &token,
        ))
        .await
        .expect("route the cross-tenant order");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn orders_for_an_unknown_store_is_not_found() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();
    let response = orders_app(keys, None)
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("api-3", known, None),
            &token,
        ))
        .await
        .expect("route the unknown-store order");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

/// Every `/v1` refusal comes back in the documented envelope, not as plain text
/// (`docs/naming-and-api.md` §4, AIP-193).
///
/// `/v1` is the surface with callers outside this repository, so it is the one where the shape of a
/// refusal is a contract rather than a detail. Before this slice the bodies were plain strings and
/// **nothing asserted them** — which is how they stayed plain while the envelope existed — so these
/// assertions are the coverage, not just a regression guard.
#[tokio::test]
async fn a_v1_refusal_comes_back_in_the_documented_envelope() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, _price) = known_menu_item();

    // A store the caller's tenant does not own: one generic 404, and now a structured one.
    let response = orders_app(keys, None)
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("api-envelope", known, None),
            &token,
        ))
        .await
        .expect("route the unknown-store order");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], 404, "got {body}");
    assert_eq!(body["error"]["status"], "NOT_FOUND");
    assert_eq!(body["error"]["message"], "no such store");
    assert!(
        body["error"]["details"].is_null(),
        "a refusal that is not about a field carries no details at all, rather than an empty \
         array: {body}"
    );
}

/// A field-level refusal names the field and a stable reason.
///
/// The `message` is prose a person reads and may be reworded; `reason` is the token a client
/// branches on. Asserting both is what keeps them from collapsing into one.
#[tokio::test]
async fn a_v1_refusal_about_a_field_names_the_field_and_a_stable_reason() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::ReadRollups]);

    let response = http::router(app(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        keys,
    ))
    .oneshot(get("/v1/stores/not-a-ulid/rollups/daily", Some(&token)))
    .await
    .expect("route the request");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], 400, "got {body}");
    assert_eq!(body["error"]["status"], "INVALID_ARGUMENT");
    assert_eq!(body["error"]["details"][0]["field"], "store_id");
    assert_eq!(body["error"]["details"][0]["reason"], "NOT_A_ULID");
}

/// The `401` keeps its `WWW-Authenticate` header now that its body is built by the shared helper.
///
/// The header is the part a conversion like this quietly drops: it is set on the response *after*
/// the body is built, so replacing the body construction is exactly where it would be lost. A
/// client that cannot see the scheme does not know how to present a key at all.
#[tokio::test]
async fn an_unauthenticated_v1_call_is_enveloped_and_still_names_the_scheme() {
    let response = http::router(app(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
    ))
    .oneshot(get("/v1/stores/whatever/rollups/daily", None))
    .await
    .expect("route the request");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(
        response.headers().contains_key("www-authenticate"),
        "the challenge header survives the envelope"
    );
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], 401, "got {body}");
    assert_eq!(body["error"]["status"], "UNAUTHENTICATED");
    assert!(
        body["error"]["details"].is_null(),
        "no field-level reason on a credential failure — that would be the oracle the one generic \
         401 exists to avoid: {body}"
    );
}

#[tokio::test]
async fn orders_without_the_place_orders_scope_is_forbidden() {
    let keys = FakeKeys::default();
    // A valid key, but only a read scope — never authorised to write.
    let token = issue_key(&keys, tenant(), &[Scope::ReadRollups]);
    let (known, _price) = known_menu_item();
    let response = orders_app(keys, Some(tenant()))
        .oneshot(post_json_bearer(
            "/v1/orders",
            &order_body("api-4", known, None),
            &token,
        ))
        .await
        .expect("route the under-scoped order");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn orders_without_a_bearer_is_unauthorized() {
    let keys = FakeKeys::default();
    let (known, _price) = known_menu_item();
    let response = orders_app(keys, Some(tenant()))
        .oneshot(post_json("/v1/orders", &order_body("api-5", known, None)))
        .await
        .expect("route the unauthenticated order");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_qr_order_awaits_staff_confirmation_and_a_stale_quote_is_repriced() {
    let keys = FakeKeys::default();
    let token = issue_key(&keys, tenant(), &[Scope::PlaceOrders]);
    let (known, price) = known_menu_item();
    // A quote that differs from the store's price, and a table id (a QR order).
    let stale = serde_json::json!({
        "currency_code": price.currency_code.as_str(),
        "amount_minor": price.amount_minor.saturating_add(1),
    });
    let mut body = order_body("api-qr", known, Some(stale));
    body["table_id"] = serde_json::json!(Ulid::from_u128(0x7AB1E).to_string());
    let response = orders_app(keys, Some(tenant()))
        .oneshot(post_json_bearer("/v1/orders", &body, &token))
        .await
        .expect("route the QR order");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(
        value["awaiting_staff_confirmation"].as_bool(),
        Some(true),
        "a QR order waits for staff (ADR-0012)"
    );
    assert_eq!(
        value["repriced"].as_bool(),
        Some(true),
        "a stale quote is reported, not honoured"
    );
}
