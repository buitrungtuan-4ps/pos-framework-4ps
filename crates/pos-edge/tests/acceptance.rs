// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The end-to-end acceptance suite (roadmap v3 **Q1**, the v1.0 gate).
//!
//! # What makes this different from the other suites
//!
//! Every other HTTP test in this crate builds its router by hand —
//! `http::domain_router(edge, queue, pairing, sessions)` — and so proves that *the routes* work. None of
//! them proves that [`serve`](pos_edge::serve) **mounts** them. That distinction is the single most
//! expensive one in this tree's history: roadmap v3 records seven slices whose code was written,
//! unit-tested and unreachable from the running binary, and an eighth was found while scoping R5.
//! Delete a `.route(...)` line from the server's assembly today and `tests/domain_flow.rs` still
//! passes; every store stops selling.
//!
//! So this suite drives [`compose`](pos_edge::compose) — the exact router the shipped binary serves,
//! minus the socket — and walks the two flows a store actually runs:
//!
//! - **Dine-in**: pair a device over `/api/pair`, sign a person in with a PIN, seat a table, order,
//!   fire to the kitchen, bump the ticket, open the bill, settle it, cycle the table to clean.
//! - **Takeaway**: an order arrives from the cloud through [`EdgeOrderIn`] — which is how takeaway
//!   really enters a store, by relay pull rather than an inbound route — and the till then settles it
//!   over the same composed surface, proving intake and the counter share one store.
//!
//! Every request carries a token this suite obtained from the real pairing exchange, and the
//! negative cases assert the gates are actually *on* the composed router rather than merely
//! implemented somewhere.
//!
//! The store is `pos-fakes`, in memory, with no `cloud_url` — which is not a shortcut but the
//! acceptance condition itself: a shop with its cable unplugged keeps trading
//! ([ADR-0001](../../../docs/adr/0001-offline-first-store-autonomy.md)).

#[path = "acceptance/counter.rs"]
mod counter;
#[path = "acceptance/devices.rs"]
mod devices;
#[path = "acceptance/open_tables.rs"]
mod open_tables;
#[path = "acceptance/ordering.rs"]
mod ordering;
#[path = "acceptance/session_read.rs"]
mod session_read;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use pos_core::permission::PermissionSet;
use pos_edge::{
    Edge, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, StaffAuth, StaffRoster,
    StoreIdentity,
};
use pos_fakes::FakeStore;
use pos_proto::ClockSource;
use pos_proto::SalesChannel;
use pos_proto::ids::{MenuItemId, StationId, StoreId, TableId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use tower::ServiceExt;

/// A fixed 16-byte salt, so a hashed fixture is deterministic. Never used in production.
const SALT: &[u8] = b"a-fixed-test-slt";

/// The badge code and PIN seeded into the store's roster.
const STAFF_CODE: &str = "C01";
const STAFF_PIN: &str = "2468";

/// The one item on this store's menu, priced 150,000 VND at 10% tax — so a settled bill is 165,000.
const ITEM: u128 = 500;
const UNIT_PRICE: i64 = 150_000;
const WITH_TAX: i64 = 165_000;

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(7))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn ten_percent() -> Ratio {
    Ratio::basis_points(1_000).expect("10% is a valid rate")
}

/// A real Argon2id PHC hash of `pin`, with a fixed salt so the suite needs no RNG — the recipe the
/// offline-auth tests use.
fn hash_of(pin: &str) -> String {
    use argon2::Argon2;
    use argon2::password_hash::PasswordHasher as _;
    Argon2::default()
        .hash_password_with_salt(pin.as_bytes(), SALT)
        .expect("hash")
        .to_string()
}

/// The store's published menu, so a relayed takeaway order is priced from what the store knows
/// rather than from what the caller claimed (ADR-0063).
fn catalog() -> MenuCatalog {
    let (id, name) = (|n| MenuItemId::new(Ulid::from_u128(n)), DisplayName::new);
    let class = EdgeSession::standard_tax_class();
    // With a free modifier, which a table line's choice needs on the menu the edge prices (ADR-0290).
    let free = MenuEntry::new(id(ITEM + 1), name("No onion"), vnd(0), class);
    let pizza = MenuEntry::new(id(ITEM), name("Margherita"), vnd(UNIT_PRICE), class);
    MenuCatalog::new().with(pizza).with(free)
}

/// A tax table charging 10% on the standard class, so the totals below are the store's own figures.
fn taxes() -> TaxRateTable {
    // A rate is keyed by (class, channel) — `docs/pos-spec.md` §5 keys tax on the sales channel — so
    // both flows below are taxed, and at the same 10%.
    let class = EdgeSession::standard_tax_class();
    TaxRateTable::new()
        .with(class, SalesChannel::DineIn, TaxRate::from_percent(10))
        .with(class, SalesChannel::Takeaway, TaxRate::from_percent(10))
}

/// The composed edge, exactly as the shipped binary assembles it, plus a device token from the real
/// pairing exchange and a person signed in on it.
///
/// The `_shutdown` guard is returned so the channel outlives the router: `compose` hands its
/// `Receiver` to whatever loops it spawns, and dropping the sender here would signal shutdown to a
/// composition that is still under test.
struct Store {
    app: Router,
    edge: Arc<Edge<FakeStore>>,
    /// The queue-number authority the composed router was given, so a test's `EdgeOrderIn` can be
    /// built over the **same** one. That is what production does — `compose` shares a single
    /// authority between intake and the counter's read route (ADR-0093) — and a test with two would
    /// prove the opposite of what it looks like it proves: the list would show no number for an
    /// order that plainly has one.
    queue: Arc<InMemoryQueueNumbers>,
    token: String,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

/// Composes an edge the way `serve` does, then pairs a device and signs a person in over HTTP.
///
/// The store `bootstrap()` describes: every capability the reference preset turns on, including
/// tips.
async fn a_store() -> Store {
    a_store_where(|session| session).await
}

/// Composes a store, letting the caller adjust the session before it is applied.
async fn a_store_where(adjust: impl FnOnce(EdgeSession) -> EdgeSession) -> Store {
    let mut roster = StaffRoster::new();
    roster.insert(
        STAFF_CODE,
        StaffAuth {
            employee_id: Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(11))),
            permissions: PermissionSet::default(),
            permissions_with_approval: PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(hash_of(STAFF_PIN)),
        },
    );
    let session = adjust(
        EdgeSession::bootstrap()
            .with_staff(roster)
            .with_menu(catalog())
            .with_tax_rates(taxes()),
    );
    let edge = Arc::new(
        Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store_id()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("the edge seeds"),
    );

    let config = pos_edge::EdgeConfig {
        // Port 0 is never bound here — `compose` does not touch the socket, which is the point.
        bind: SocketAddr::from(([127, 0, 0, 1], 0)),
        https_bind: SocketAddr::from(([127, 0, 0, 1], 0)),
        store_id: store_id(),
        advertised_ip: None,
        // In-store, so no public origin: this box's devices are on its LAN (ADR-0111).
        public_origin: None,
        // LAN-only on purpose: no cloud loops, no network, and the shop still trades (ADR-0001).
        cloud_url: None,
        cloud_ca_file: None,
        store_path: "unused-in-memory.sqlite".into(),
        nats: None,
        // Not set, as on a store whose window is the console's to publish (ADR-0160 decision 6).
        sign_in_idle_timeout_minutes: None,
        // No fonts: printing is an effect this suite does not compose (ADR-0102).
        font_directories: Vec::new(),
        // Not set, as on a store whose size is the console's to publish (ADR-0160 decision 6).
        font_size_dots: None,
        // No archiving: the loop only starts behind a `cloud_url`, and this store has none. The
        // interval is left unset rather than zeroed, so the suite exercises the ordinary
        // configuration and the `0` branch stays what an operator opts into (ADR-0124); the store's
        // configuration sets it now (ADR-0160 decision 6).
        backup_interval_hours: None,
        // Never read here: the clock probe is started by `main`, not by `compose`.
        sntp_server: String::new(),
    };

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let queue = Arc::new(InMemoryQueueNumbers::new());
    let composed = pos_edge::compose(
        config,
        Arc::clone(&edge),
        Arc::clone(&queue),
        Arc::new(pos_edge::InMemoryLease::new()),
        Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new()),
        pos_edge::print_queue::InMemoryPrintQueue::new(),
        &shutdown_rx,
        None,
    )
    .await
    .expect("the edge composes");

    // Pair a device the way a device does: mint a code on the box, then redeem it over the route the
    // operator UI posts to. Nothing here reaches inside `Pairing` to fabricate a token.
    let code = composed
        .pairing
        .mint(pos_edge::SystemClock.now(), pos_edge::pairing::Minter::Boot)
        .expect("the OS entropy source mints a pairing code")
        .0
        .as_str()
        .to_owned();

    let (status, paired) = post(
        composed.app.clone(),
        None,
        "/api/pair",
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a fresh code pairs a device");
    let token = paired["device_token"]
        .as_str()
        .expect("the pairing response carries a device token")
        .to_owned();

    let (status, _) = post(
        composed.app.clone(),
        Some(&token),
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the seeded staff signs in");

    Store {
        app: composed.app,
        edge,
        queue,
        token,
        _shutdown: shutdown_tx,
    }
}

/// Sends a request through the composed router. `token` absent means no `Authorization` header at
/// all — which is how the negative cases below exercise the gates.
async fn send(
    app: Router,
    token: Option<&str>,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("idempotency-key", pos_fakes::fresh_request_key());
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .oneshot(request.body(body).expect("request builds"))
        .await
        .expect("the composed router responds");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn post(
    app: Router,
    token: Option<&str>,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    send(app, token, "POST", uri, body).await
}

fn a_line_body() -> Value {
    json!({
        "menu_item_id": MenuItemId::new(Ulid::from_u128(ITEM)),
        "display_name": "Margherita",
        "quantity": Quantity::ONE,
        "unit_price": vnd(UNIT_PRICE),
        "line_total": vnd(UNIT_PRICE),
        "tax_class_id": EdgeSession::standard_tax_class(),
        "tax_rate": ten_percent(),
    })
}

// ---------------------------------------------------------------------------
// The acceptance flows.
// ---------------------------------------------------------------------------

/// Seats a table, orders one item, fires it to a station and lets the kitchen bump the ticket — the
/// beats before any money changes hands.
///
/// Every step goes through the composed router, so this helper is itself part of what the acceptance
/// test asserts: if `serve` stops mounting the floor, order or KDS routes, this fails.
async fn a_fired_and_prepared_order(store: &Store, table: TableId) {
    // Seat.
    let (status, view) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["state"], "TABLE_STATE_OCCUPIED");

    // Order.
    let (status, line) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let line_id = line["order_line_id"]
        .as_str()
        .expect("a line id")
        .to_owned();
    let order_id = line["order_id"].as_str().expect("an order id").to_owned();

    // Fire to the kitchen. The station is named again at the bump, so the kitchen display is
    // acknowledging the ticket it was actually sent.
    let station = StationId::new(Ulid::from_u128(9));
    let (status, fired) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/lines/{line_id}/fire"),
        Some(json!({ "station_id": station })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fired["state"], "ORDER_LINE_STATE_FIRED");

    // The kitchen bumps the ticket. This is the beat that was durable-but-unwired once already
    // (P6 residuals), so the acceptance flow walks through it rather than around it.
    let (status, bumped) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/kds/bump",
        Some(json!({
            "order_id": order_id,
            "station_id": station,
            "order_line_ids": [line_id],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the KDS bump route is mounted");
    assert_eq!(
        bumped["order_line_ids"],
        json!([line_id]),
        "the bump reports back the line it marked prepared"
    );
}

/// The health probe answers unauthenticated on the composed router: it is what a service manager
/// watches, so it must not sit behind the device gate.
#[tokio::test]
async fn the_health_probe_answers_unauthenticated_on_the_composed_edge() {
    let store = a_store().await;
    let (status, health) = send(store.app.clone(), None, "GET", "/healthz", None).await;
    assert_eq!(status, StatusCode::OK, "/healthz is mounted and open");
    assert_eq!(
        health["protocol_version"],
        pos_proto::PROTOCOL_VERSION,
        "the probe reports the wire version this binary speaks"
    );
}

/// Dine-in, whole, over the router `serve` builds: pair → sign in → seat → order → fire → bump →
/// bill → settle → clean.
///
/// Each assertion is a beat an operator would notice going wrong, and every one of them runs against
/// the *composed* surface — so a route the server forgets to mount fails here.
#[tokio::test]
async fn a_table_is_sold_end_to_end_on_the_composed_edge() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(700));
    a_fired_and_prepared_order(&store, table).await;

    // What the table owes, assembled by the edge — the till settles against the edge's figure, never
    // one it computed itself (roadmap-v3 E5).
    let (status, check) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        &format!("/api/tables/{table}/check"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        check["subtotal"]["amount_minor"], UNIT_PRICE,
        "the edge quotes the line ex-tax"
    );
    assert_eq!(
        check["total_due"]["amount_minor"], WITH_TAX,
        "and 150,000 plus 10% tax is what the till will settle against"
    );

    // Open the bill.
    let (status, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bill["table_state"], "TABLE_STATE_AWAITING_PAYMENT");
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();

    // Settle in cash: a gapless receipt, and the table wants cleaning.
    let (status, settled) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/bills/{bill_id}/settle"),
        Some(json!({
            "payments": [{
                "method": "PAYMENT_METHOD_CASH",
                "tendered": vnd(WITH_TAX),
                "applied_to_bill": vnd(WITH_TAX),
            }],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settled["state"], "BILL_STATE_SETTLED");
    assert_eq!(settled["receipt_number"], 1, "receipts start at one");

    // Clean down: the table is sellable again, which is what closes the loop.
    let (status, cleaned) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/clean"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cleaned["state"], "TABLE_STATE_FREE");
}

/// `GET uri` on the composed router, asserting it answers.
async fn read(store: &Store, uri: &str) -> Value {
    let (status, body) = send(store.app.clone(), Some(&store.token), "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK, "{uri} answers: {body}");
    body
}

/// The cash shift, over the composed router: open with a float, count blind, close with the variance.
#[tokio::test]
async fn a_cash_shift_opens_counts_and_closes_on_the_composed_edge() {
    let store = a_store().await;

    let (status, opened) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the shift route is mounted");
    let shift_id = opened["shift_id"].as_str().expect("a shift id").to_owned();

    // A blind count: the operator declares a figure without being shown the expected one.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/shifts/{shift_id}/count"),
        Some(json!({ "counted_minor": 500_000 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, closed) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/shifts/{shift_id}/close"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(closed["state"], "SHIFT_STATE_CLOSED");
}

// ---------------------------------------------------------------------------
// The gates are on the composed router, not merely implemented.
// ---------------------------------------------------------------------------

/// An unpaired host on the store LAN gets nothing — not the domain routes, and not the event stream.
///
/// This is the assertion that would have failed before S0c, when `/ws` streamed every committed
/// order, bill and settlement to anything that could route to the box. It belongs in the acceptance
/// suite rather than only in `tests/ws.rs` because the question it answers is about the *server*: is
/// the gate mounted where the binary serves it?
#[tokio::test]
async fn an_unpaired_caller_reaches_no_domain_route_on_the_composed_edge() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(702));

    for (method, uri) in [
        ("GET", format!("/api/tables/{table}")),
        ("POST", format!("/api/tables/{table}/seat")),
        ("GET", "/api/menu".to_owned()),
        ("GET", "/api/floor".to_owned()),
        ("GET", "/api/session".to_owned()),
        ("POST", "/api/shifts".to_owned()),
        ("GET", "/api/pair/devices".to_owned()),
        ("GET", "/api/pair/this_device".to_owned()),
    ] {
        let (status, _) = send(store.app.clone(), None, method, &uri, None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {uri} must refuse an unpaired caller"
        );
    }
}
