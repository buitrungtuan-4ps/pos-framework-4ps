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

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::{
    Edge, EdgeOrderIn, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, RoleIds, StaffAuth,
    StaffRoster, StoreIdentity,
};
use pos_fakes::FakeStore;
use pos_ports::order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderIn};
use pos_proto::ClockSource;
use pos_proto::ids::{MenuItemId, StationId, StoreId, TableId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuBook, MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{Open, SalesChannel};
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
    MenuCatalog::new()
        .with(MenuEntry::new(
            MenuItemId::new(Ulid::from_u128(ITEM)),
            DisplayName::new("Margherita"),
            vnd(UNIT_PRICE),
            EdgeSession::standard_tax_class(),
        ))
        // A free modifier, so a table line can carry a choice the edge can price (ADR-0290).
        .with(MenuEntry::new(
            MenuItemId::new(Ulid::from_u128(ITEM + 1)),
            DisplayName::new("No onion"),
            vnd(0),
            EdgeSession::standard_tax_class(),
        ))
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

/// The same store with tips turned off, for the half of the tip contract that matters more: a till
/// told there is no tip to ask for.
async fn a_store_without_tips() -> Store {
    a_store_where(|session| {
        // Rebuilt from `NONE` rather than by clearing one bit, because `CapabilityContext` is a
        // bitset with no remove — and naming what stays is the honest way to say "everything except
        // tips" anyway.
        let mut capabilities = pos_core::capability::CapabilityContext::NONE;
        for capability in pos_core::capability::Capability::ALL
            .iter()
            .copied()
            .filter(|capability| *capability != pos_core::capability::Capability::Tips)
        {
            capabilities.insert(capability);
        }
        session.with_capabilities(capabilities)
    })
    .await
}

/// The same store with seat-level ordering on. `Capability::Seats` is **off** in the reference
/// preset — most counters have no seats — so the default store below is the one that refuses a seat,
/// and this is the one that takes it.
async fn a_store_with_seats() -> Store {
    a_store_where(|session| {
        let capabilities = session
            .capabilities
            .with(pos_core::capability::Capability::Seats);
        session.with_capabilities(capabilities)
    })
    .await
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
        // No fonts: this suite exercises the domain, and printing is an effect it does not compose.
        // A store that does load them still prints ASCII the same way (ADR-0102).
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
        .header("content-type", "application/json");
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
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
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
        "note_present": false,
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

/// What `GET /api/orders/live` answers right now.
///
/// A helper because the flow below asks the same question four times — before a bill, after one,
/// and after the money — and the point of each is the *answer*, not the request.
async fn live_orders(store: &Store) -> Value {
    let (status, live) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/orders/live",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the live-orders route is mounted");
    live
}

/// Every fact the live read has to carry about the two lines the flow below left open.
///
/// Its own function because the flow's three beats — read, bill, settle — each deserve to read as
/// one thing, and this is the longest of them by far.
fn assert_the_lines_read_back(open: &Value, second_line: &str) {
    let lines = open["lines"].as_array().expect("the order's lines");
    assert_eq!(lines.len(), 2, "both lines come back: {open}");
    assert_eq!(
        lines[0]["state"], "ORDER_LINE_STATE_FIRED",
        "the first is with the kitchen"
    );
    assert_eq!(
        lines[0]["bumped"], true,
        "and already made — without this a kitchen display coming online re-shows a ticket the \
         cooks have finished"
    );
    assert_eq!(
        lines[1]["order_line_id"], second_line,
        "the second is the one just added, named by the id a fire or a void is addressed to"
    );
    assert_eq!(
        lines[1]["state"], "ORDER_LINE_STATE_ADDED",
        "and it has not been sent"
    );
    assert_eq!(
        lines[1]["bumped"], false,
        "nor made, because it was never sent"
    );
    assert_eq!(
        lines[1]["display_name"], "Margherita",
        "with the name the store's menu spells"
    );
    assert_eq!(
        lines[1]["line_total"]["amount_minor"], UNIT_PRICE,
        "and the figure captured when it was added, not a fresh lookup"
    );
    assert_eq!(
        lines[1]["modifier_menu_item_ids"],
        json!([MenuItemId::new(Ulid::from_u128(ITEM + 1)).to_string()]),
        "and what was chosen for it. Without this a kitchen display switched on mid-service — the \
         device this route exists for — rebuilds every ticket as a bare item name, and a fired line \
         consumes the base recipe *plus one per modifier* (§8), so the cook is being asked to make \
         something the board will not name"
    );
    assert_eq!(
        lines[0]["modifier_menu_item_ids"],
        json!([]),
        "a line that carries none says so, rather than leaving the key off for a reader to guess at"
    );
    assert!(
        lines[0]["seat"].is_null(),
        "a line ordered for the table carries no seat, and says so by omission rather than by a \
         zero that would read as seat number nought"
    );
}

/// A device that was not running when the order was taken can still draw it.
///
/// The bug this pins: lines reach a device on the fan-out, and the fan-out carries what happens
/// *next*. A till that reloaded, a tablet that woke from sleep and a kitchen display switched on
/// mid-service had nothing to ask — so each drew an empty order, and an empty board, over food that
/// existed. `GET /api/orders/live` is what they ask instead of the events they missed, and the three
/// facts it has to carry are asserted here: the id to act on a line, where the line has got to, and
/// whether a station already made it.
///
/// The settle at the end is the other half of the contract. The list is the store's live trading,
/// not its log: an order that has been paid for leaves it, which is what keeps a device's first read
/// the size of the shop rather than the size of the day.
#[tokio::test]
async fn a_device_that_missed_the_events_reads_what_is_open() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(701));
    a_fired_and_prepared_order(&store, table).await;

    // A second line, left unfired, so the read has both states to tell apart — and carrying a
    // modifier, so the read has to answer for that too (ADR-0127).
    let mut with_a_choice = a_line_body();
    with_a_choice["modifier_menu_item_ids"] =
        json!([MenuItemId::new(Ulid::from_u128(ITEM + 1)).to_string()]);
    let (status, second) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/lines"),
        Some(with_a_choice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let second_line = second["order_line_id"]
        .as_str()
        .expect("a line id")
        .to_owned();

    let live = live_orders(&store).await;
    let orders = live.as_array().expect("a list of orders");
    assert_eq!(orders.len(), 1, "one order is open: {live}");
    let open = &orders[0];
    assert_eq!(
        open["table_id"],
        table.to_string(),
        "named with its table, so the order screen knows which table it belongs to"
    );
    assert!(
        open["bill_id"].is_null(),
        "no bill open on it yet, so a device that reloads opens one rather than resuming"
    );

    assert_the_lines_read_back(open, &second_line);

    // Open a bill: a device that reloads on the payment screen has to resume this one rather than
    // ask for a second, which the domain refuses.
    let (status, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();
    let live = live_orders(&store).await;
    assert_eq!(
        live[0]["bill_id"], bill_id,
        "the open bill comes with the order: {live}"
    );

    // Settled, and gone: what a device reads at boot is the shop, not the day.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/bills/{bill_id}/settle"),
        Some(json!({
            "payments": [{
                "method": "PAYMENT_METHOD_CASH",
                "tendered": vnd(WITH_TAX * 2),
                "applied_to_bill": vnd(WITH_TAX * 2),
            }],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let live = live_orders(&store).await;
    assert_eq!(
        live.as_array().expect("a list").len(),
        0,
        "a paid order leaves the list: {live}"
    );
}

/// `GET uri` on the composed router, asserting it answers.
async fn read(store: &Store, uri: &str) -> Value {
    let (status, body) = send(store.app.clone(), Some(&store.token), "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK, "{uri} answers: {body}");
    body
}

/// Seats `table`, sells it two things, opens its bill and splits it one line per part, all over the
/// composed router. Returns the source bill, its two parts and the two lines, each in order.
async fn a_table_split_two_ways(
    store: &Store,
    table: TableId,
) -> (String, Vec<String>, Vec<String>) {
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut lines = Vec::new();
    for _ in 0..2 {
        let (status, line) = post(
            store.app.clone(),
            Some(&store.token),
            &format!("/api/tables/{table}/lines"),
            Some(a_line_body()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        lines.push(
            line["order_line_id"]
                .as_str()
                .expect("a line id")
                .to_owned(),
        );
    }
    let (status, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let source = bill["bill_id"].as_str().expect("a bill id").to_owned();
    let (status, split) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/bills/{source}/split"),
        Some(json!({ "parts": [[lines[0]], [lines[1]]] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{split}");
    let parts = split["bill_ids"]
        .as_array()
        .expect("the parts")
        .iter()
        .map(|id| id.as_str().expect("a bill id").to_owned())
        .collect();
    (source, parts, lines)
}

/// A table whose bill is split is read **part by part** over the composed edge
/// ([ADR-0128](../../../docs/adr/0128-a-bill-splits-and-merges.md)).
///
/// The split route has been mounted since the record was written; what a till could not do was read
/// the result. The table's check answered with the newest part alone, so a table split two ways
/// quoted half of what it owed, and the live read named that one part, so a till that reloaded
/// mid-split had no id for the others. These are the reads a till settling a split table makes: each
/// part by its own id, the table as a whole, and every part still open.
#[tokio::test]
async fn a_split_table_is_read_part_by_part_on_the_composed_edge() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(705));
    let (source, parts, lines) = a_table_split_two_ways(&store, table).await;

    // Each part, by its own id: what it owes and which line it covers.
    let first = read(&store, &format!("/api/bills/{}/check", parts[0])).await;
    assert_eq!(first["state"], "BILL_STATE_OPEN");
    assert_eq!(first["order_line_ids"], json!([lines[0]]));
    assert_eq!(first["total_due"]["amount_minor"], WITH_TAX);
    assert_eq!(first["subtotal"]["amount_minor"], UNIT_PRICE);

    // The source owes nothing more, and says so.
    let split_source = read(&store, &format!("/api/bills/{source}/check")).await;
    assert_eq!(split_source["state"], "BILL_STATE_SPLIT");

    // The table owes both parts, and the live read names both.
    let check = read(&store, &format!("/api/tables/{table}/check")).await;
    assert_eq!(check["total_due"]["amount_minor"], WITH_TAX * 2);
    let live = live_orders(&store).await;
    assert_eq!(
        live[0]["open_bill_ids"],
        json!(parts),
        "every open part: {live}"
    );

    // One guest pays; the table owes the other part, and that part is the one left open.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/bills/{}/settle", parts[0]),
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
    let check = read(&store, &format!("/api/tables/{table}/check")).await;
    assert_eq!(check["total_due"]["amount_minor"], WITH_TAX);
    let live = live_orders(&store).await;
    assert_eq!(live[0]["open_bill_ids"], json!([parts[1]]), "{live}");

    // A path that is not a bill id is malformed, as it is on every other bill route.
    let (status, _) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/bills/not-a-ulid/check",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// The floor says when each seated table's guests sat down, so a floor plan can show how long a
/// table has been sitting — and a till that reloads shows the same figure as one that watched.
///
/// A table is seated before anything is ordered, and the live read lists orders with lines, so the
/// time rides on the floor read beside the table's state. The table that is sitting has a time, the
/// free one has none, and once the table has paid and been cleaned it has none again.
#[tokio::test]
async fn the_floor_says_when_each_seated_table_sat_down() {
    use pos_proto::floor::{FloorArea, FloorPlan, FloorTable};
    use pos_proto::ids::AreaId;

    let seated = TableId::new(Ulid::from_u128(706));
    let free = TableId::new(Ulid::from_u128(707));
    let table = |table_id: TableId, label: &str| FloorTable {
        table_id,
        label: DisplayName::new(label),
        seats: 4,
        position: None,
    };
    let store = a_store_where(|session| {
        session.with_floor(FloorPlan::new().with(FloorArea::top(
            AreaId::new(Ulid::from_u128(1)),
            DisplayName::new("Main hall"),
            vec![table(seated, "6"), table(free, "7")],
        )))
    })
    .await;

    let before = pos_edge::SystemClock.now();
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{seated}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let after = pos_edge::SystemClock.now();

    let floor = read(&store, "/api/floor").await;
    let since: pos_proto::time::Timestamp = floor["seated_times"][seated.to_string()]
        .as_str()
        .expect("a seated table says when: {floor}")
        .parse()
        .expect("a timestamp");
    assert!(
        before.as_milliseconds_since_epoch() <= since.as_milliseconds_since_epoch()
            && since.as_milliseconds_since_epoch() <= after.as_milliseconds_since_epoch(),
        "sat down while it was being seated: {before} <= {since} <= {after}"
    );
    assert!(
        floor["seated_times"][free.to_string()].is_null(),
        "nobody is sitting at a free table: {floor}"
    );

    // Paid and cleaned: the table is free again, and has no time.
    let (_, line) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{seated}/lines"),
        Some(a_line_body()),
    )
    .await;
    assert!(line["order_line_id"].is_string(), "{line}");
    let (_, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{seated}/bill"),
        None,
    )
    .await;
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();
    let (status, _) = post(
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
    let floor = read(&store, "/api/floor").await;
    assert!(
        floor["seated_times"][seated.to_string()].is_null(),
        "a table that has paid is waiting to be cleaned, not sitting: {floor}"
    );
}

/// Guests move to another table over the composed edge, and take their order with them.
///
/// The order they bring has a line the kitchen has already made, because that is when guests move:
/// mid-meal. Every read a device boots from follows them (the floor's states and seated times, the
/// live orders, both tables' checks), and they pay at the table they moved to.
#[tokio::test]
async fn guests_move_to_another_table_on_the_composed_edge() {
    use pos_proto::floor::{FloorArea, FloorPlan, FloorTable};
    use pos_proto::ids::AreaId;

    let from = TableId::new(Ulid::from_u128(709));
    let to = TableId::new(Ulid::from_u128(710));
    let table = |table_id: TableId, label: &str| FloorTable {
        table_id,
        label: DisplayName::new(label),
        seats: 4,
        position: None,
    };
    let store = a_store_where(|session| {
        session.with_floor(FloorPlan::new().with(FloorArea::top(
            AreaId::new(Ulid::from_u128(1)),
            DisplayName::new("Main hall"),
            vec![table(from, "9"), table(to, "10")],
        )))
    })
    .await;
    a_fired_and_prepared_order(&store, from).await;
    let sat_down = read(&store, "/api/floor").await["seated_times"][from.to_string()].clone();
    assert!(sat_down.is_string(), "a seated table says when");

    let (status, moved) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{from}/transfer"),
        Some(json!({ "to_table_id": to })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the transfer route is mounted: {moved}"
    );
    assert_eq!(moved["from_table"]["state"], "TABLE_STATE_NEEDS_CLEANING");
    assert_eq!(moved["to_table"]["state"], "TABLE_STATE_OCCUPIED");

    let floor = read(&store, "/api/floor").await;
    assert_eq!(
        floor["table_states"][from.to_string()],
        "TABLE_STATE_NEEDS_CLEANING"
    );
    assert_eq!(
        floor["table_states"][to.to_string()],
        "TABLE_STATE_OCCUPIED"
    );
    assert_eq!(
        floor["seated_times"][to.to_string()],
        sat_down,
        "they sat down when they did: {floor}"
    );
    assert!(floor["seated_times"][from.to_string()].is_null(), "{floor}");

    let live = live_orders(&store).await;
    let orders = live.as_array().expect("the live orders");
    assert_eq!(orders.len(), 1, "{live}");
    assert_eq!(orders[0]["order_id"], moved["order_id"]);
    assert_eq!(orders[0]["table_id"], to.to_string(), "{live}");
    let check = read(&store, &format!("/api/tables/{to}/check")).await;
    assert_eq!(check["total_due"]["amount_minor"], WITH_TAX);
    let left = read(&store, &format!("/api/tables/{from}/check")).await;
    assert_eq!(left["total_due"]["amount_minor"], 0, "{left}");

    let (status, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{to}/bill"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "they pay where they sit: {bill}");
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{to}/transfer"),
        Some(json!({ "to_table_id": from })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "and once they have asked for the bill they stay"
    );
}

/// Staff mark an item sold out over the composed edge, and every till reading the menu sees it —
/// then bring it back.
///
/// The menu read says both what can be sold (`available`) and why not (`sold_out`), so a till can
/// offer to restore an item staff marked without offering to restore one the console withdrew.
#[tokio::test]
async fn an_item_is_marked_sold_out_and_restored_on_the_composed_edge() {
    let store = a_store().await;
    let item = MenuItemId::new(Ulid::from_u128(ITEM));
    let listed = |menu: &Value| {
        menu["items"]
            .as_array()
            .expect("the price book")
            .iter()
            .find(|entry| entry["menu_item_id"] == item.to_string())
            .cloned()
            .expect("the item is on the menu")
    };

    let (status, marked) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/menu/{item}/sold-out"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the sold-out route is mounted: {marked}"
    );
    assert_eq!(marked["sold_out"], true);
    let entry = listed(&read(&store, "/api/menu").await);
    assert_eq!(entry["available"], false, "a sold-out item is not sellable");
    assert_eq!(entry["sold_out"], true, "and the menu says why");

    // A line for it is refused, whatever the device that sent it was showing.
    let table = TableId::new(Ulid::from_u128(708));
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a sold-out item cannot be ordered"
    );

    let (status, restored) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/menu/{item}/restore"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["sold_out"], false);
    let entry = listed(&read(&store, "/api/menu").await);
    assert_eq!(entry["available"], true);
    assert_eq!(entry["sold_out"], false);
}

/// One tap sends the whole order, and sending it twice is not an error.
///
/// The operator's act is "send this order". It was one tap and one round trip per line, because the
/// screen carried a Send button on every row — a table of six was six taps, and a failure halfway
/// left three lines with the kitchen and three not, with nothing on the screen saying which.
///
/// What this pins is the shape that replaces it: every unsent line moves in one call, a line already
/// with the kitchen is left alone rather than sent twice, and an order with nothing to send answers
/// `200` with an empty list. That last one is the case two devices tapping Send on the same table
/// produce, and a refusal there would be a refusal nobody could act on.
#[tokio::test]
async fn one_send_moves_every_unsent_line_and_sending_again_is_a_no_op() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(702));
    let (status, seated) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seated["state"], "TABLE_STATE_OCCUPIED");

    let mut order_id = String::new();
    for _ in 0..3 {
        let (status, line) = post(
            store.app.clone(),
            Some(&store.token),
            &format!("/api/tables/{table}/lines"),
            Some(a_line_body()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        order_id = line["order_id"].as_str().expect("an order id").to_owned();
    }

    let station = StationId::new(Ulid::from_u128(9));
    let (status, sent) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/fire"),
        Some(json!({ "station_id": station })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the order-fire route is mounted");
    let fired = sent.as_array().expect("a list of lines");
    assert_eq!(fired.len(), 3, "one tap sent all three: {sent}");
    for line in fired {
        assert_eq!(
            line["state"], "ORDER_LINE_STATE_FIRED",
            "every line reached the kitchen: {line}"
        );
    }

    // Two devices tapping Send on the same table. The second finds the work done, which is an
    // answer, not a refusal.
    let (status, again) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/fire"),
        Some(json!({ "station_id": station })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        again.as_array().expect("a list").len(),
        0,
        "nothing left unsent, so nothing is sent twice: {again}"
    );
}

/// Three beers are one line that says three, and the kitchen cannot be told a different number
/// after the fact.
///
/// The till could only ever add **one** of a thing — `quantity: { milli: 1000 }`, hard-coded, with a
/// comment at the call site admitting it was the only quantity on offer — so an order for three was
/// three taps and three lines on the ticket. `sales.order_line.updated` has been defined in
/// `pos-proto`, with exactly this shape, since the schema was written, and nothing had ever emitted
/// it.
///
/// The second half is the half worth pinning: once a line is with the kitchen its quantity is
/// settled. The food exists and stock moved against the old number, so an amend is refused by the
/// state machine rather than by a permission — there is no PIN that makes it legal. Changing your
/// mind after sending is a void and a new line.
#[tokio::test]
async fn a_line_changes_how_many_until_the_kitchen_is_told() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(703));
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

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

    // Three of them. The body carries a quantity and no money at all — the edge extends the line
    // from the unit price it captured when the line was added.
    let (status, amended) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/lines/{line_id}/quantity"),
        Some(json!({ "quantity": Quantity::from_milli(3_000) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the quantity route is mounted");
    assert_eq!(
        amended["state"], "ORDER_LINE_STATE_ADDED",
        "the line stays where it was: {amended}"
    );

    // And the bill charges for three, which is the whole point — a quantity the check does not see
    // is a quantity the guest does not pay for.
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
        check["subtotal"]["amount_minor"],
        UNIT_PRICE * 3,
        "the check follows the amended line: {check}"
    );

    // Zero is refused at the door: taking a line off an order is a void, with its own event and its
    // own reason, and must not have a quiet second spelling.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/lines/{line_id}/quantity"),
        Some(json!({ "quantity": Quantity::ZERO })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "zero is not a quantity");

    // Send it, then try to change it. The kitchen has the ticket now.
    let station = StationId::new(Ulid::from_u128(9));
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/lines/{line_id}/fire"),
        Some(json!({ "station_id": station })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, refused) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/lines/{line_id}/quantity"),
        Some(json!({ "quantity": Quantity::from_milli(5_000) })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a fired line refuses an amend: {refused}"
    );
}

/// A seat is recorded where the store assigns seats, and refused where it does not.
///
/// `seat` has ridden `sales.order_line.added` and `LineDraft` since they were written, and the add
/// route has accepted it all along — nothing ever set it, because the till had no way to know
/// whether the store wanted to be asked. `GET /api/menu` now says, under the rule that module's
/// header sets: a flag joins the response in the change that consumes it.
///
/// The refusal is the half that makes the flag mean something. `Capability::Seats` is off by
/// default, and a flag nothing enforces is decoration — a device that asked anyway would write a
/// seat into the log of a store that does not do seats, and the by-seat split that reads it later
/// would find guests at a table nobody seated.
#[tokio::test]
async fn a_seat_is_recorded_where_the_store_assigns_seats_and_refused_where_it_does_not() {
    // The reference preset: seats off.
    let plain = a_store().await;
    let (status, menu) = send(
        plain.app.clone(),
        Some(&plain.token),
        "GET",
        "/api/menu",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(menu["seats_enabled"], false, "the preset does not do seats");

    let table = TableId::new(Ulid::from_u128(704));
    let (status, _) = post(
        plain.app.clone(),
        Some(&plain.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut seated_line = a_line_body();
    seated_line["seat"] = json!(3);
    let (status, refused) = post(
        plain.app.clone(),
        Some(&plain.token),
        &format!("/api/tables/{table}/lines"),
        Some(seated_line.clone()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a store that does not do seats refuses one: {refused}"
    );

    // A line with no seat is untouched — which is every line on every store that has this off.
    let (status, _) = post(
        plain.app.clone(),
        Some(&plain.token),
        &format!("/api/tables/{table}/lines"),
        Some(a_line_body()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a seatless line is unaffected");

    // And the same request against a store that does assign seats.
    let seated = a_store_with_seats().await;
    let (status, menu) = send(
        seated.app.clone(),
        Some(&seated.token),
        "GET",
        "/api/menu",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(menu["seats_enabled"], true, "the till is told to ask");

    let (status, _) = post(
        seated.app.clone(),
        Some(&seated.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, accepted) = post(
        seated.app.clone(),
        Some(&seated.token),
        &format!("/api/tables/{table}/lines"),
        Some(seated_line),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a store that assigns seats takes one: {accepted}"
    );

    // And it survives a reload. A server assigns seats so the food reaches the right person; the
    // projection dropped the seat the event carried, so `GET /api/orders/live` could not answer for
    // it and a till that reloaded showed a table of anonymous lines. Asserted here rather than
    // beside the modifiers, because only this store has the capability on to assert it with.
    let (status, live) = send(
        seated.app.clone(),
        Some(&seated.token),
        "GET",
        "/api/orders/live",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        live[0]["lines"][0]["seat"], 3,
        "the seat comes back with the line a device rebuilds from: {live}"
    );
}

/// Takeaway: an order relayed from the cloud is accepted, priced by the store, given a queue number,
/// and idempotent under retry.
///
/// Takeaway does not arrive by an inbound edge route — the store pulls it
/// ([ADR-0058](../../../docs/adr/0058-cloud-store-relay.md)) — so intake runs through the port, as it
/// does in the field.
///
/// This test covers **intake**: accepted, priced, queued, idempotent. Taking the money is the next
/// test down, [`a_relayed_takeaway_order_is_charged_at_the_counter`], and the split is deliberate —
/// intake and payment failed independently while the bill was table-keyed.
///
/// # What this test used to record, and how it was closed
///
/// It used to end here and say so, because **the edge had no way to settle a takeaway order**.
/// `Edge::open_bill` was the only path to a bill and it took a `TableId`: it gated on that table
/// being `Occupied` and resolved the order through `order_for_table`. A takeaway order is tableless
/// by design (roadmap-v3 PR-1b), so `order_for_table` could never find it, no route opened a bill
/// without a table, and every takeaway order a store accepted was priced, queued, fired — and could
/// not be charged for.
///
/// Writing this suite is what found that, and it was filed as its own slice rather than papered over
/// here, because closing it meant keying the bill on the order — a domain change, not a test
/// fixture. That decision is [ADR-0093](../../../docs/adr/0093-bill-keyed-on-order.md) and it has
/// landed, so the flow it blocked is now asserted rather than described.
#[tokio::test]
async fn a_relayed_takeaway_order_is_accepted_and_priced_by_the_store() {
    let store = a_store().await;
    let intake = EdgeOrderIn::new(
        Arc::clone(&store.edge),
        Arc::clone(&store.queue),
        pos_edge::system_device_id(store_id()),
    );

    // The cloud relays one Margherita, quoting a price deliberately below the store's, so the
    // repricing rule is exercised rather than assumed: a marketplace's stale cache is not authority
    // over what a shop charges.
    let order = |reference: &str, quote: i64| InboundOrder {
        external_reference: ExternalReference::parse(reference).expect("a bounded reference"),
        sales_channel: Open::from_known(SalesChannel::Takeaway),
        store_id: store_id(),
        table_id: None,
        subject_id: None,
        vendor_id: None,
        lines: vec![InboundOrderLine {
            menu_item_id: MenuItemId::new(Ulid::from_u128(ITEM)),
            quantity: Quantity::ONE,
            modifier_menu_item_ids: Vec::new(),
            quoted_unit_price: Some(vnd(quote)),
            note: None,
        }],
        placed_at: pos_edge::SystemClock.now(),
    };

    let accepted = intake
        .submit(&order("ORDER-1", UNIT_PRICE - 50_000))
        .await
        .expect("the store accepts a relayed order with no cloud reachable");
    assert!(accepted.created, "a first submit creates the order");
    assert!(
        accepted.repriced,
        "the store repriced the caller's stale quote rather than honouring it"
    );
    assert_eq!(
        accepted.total,
        vnd(UNIT_PRICE + UNIT_PRICE / 10),
        "the total is the store's own figure, not the caller's quote, and it is what the bill will \
         charge, with the takeaway rate's 10% tax (ADR-0248 decision 4)"
    );
    assert_eq!(
        accepted.queue_number,
        Some(1),
        "a counter order gets a queue number, and it starts at one"
    );

    // A retry of the same reference is the same order, not a second one — the property that stops a
    // flaky relay double-charging a customer, and the reason the intake ledger is transactional
    // (ADR-0064).
    let retried = intake
        .submit(&order("ORDER-1", UNIT_PRICE - 50_000))
        .await
        .expect("a retry is answered rather than refused");
    assert!(!retried.created, "the retry created no second order");
    assert_eq!(
        retried.order_id, accepted.order_id,
        "the retry resolves to the order the first call made"
    );
    assert_eq!(
        retried.queue_number, accepted.queue_number,
        "and it does not burn a second queue number"
    );

    // The same reference on another channel is a different order: the idempotency key is scoped by
    // channel, so a marketplace and the counter can both use "ORDER-1" without colliding.
    let elsewhere = intake
        .submit(&InboundOrder {
            sales_channel: Open::from_known(SalesChannel::DineIn),
            table_id: Some(TableId::new(Ulid::from_u128(704))),
            ..order("ORDER-1", UNIT_PRICE)
        })
        .await
        .expect("the same reference on another channel is a new order");
    assert!(elsewhere.created);
    assert_ne!(
        elsewhere.order_id, accepted.order_id,
        "one reference on two channels is two orders"
    );
}

/// Takeaway, end to end: a relayed order is **paid for at the counter**, through the routes a device
/// calls ([ADR-0093](../../../docs/adr/0093-bill-keyed-on-order.md)).
///
/// This is the flow the suite could not assert before the bill was keyed on the order, and it is
/// driven over HTTP rather than through `Edge` directly on purpose: the domain change would be worth
/// nothing to a store if the counter had no route to reach it, which is the failure mode this
/// roadmap keeps catching. So the order arrives through the port, as it does in the field, and every
/// step after that is a request a till makes.
///
/// No table is created, seated or named anywhere in this test. That is the assertion: a store that
/// has never opened a table can still take money.
#[expect(
    clippy::too_many_lines,
    reason = "one operator flow, read top to bottom: find the order on the counter list, read the \
              check, open its bill, settle in cash, see it leave the list, and be refused a second \
              bill. Splitting it into helpers would hide the order of the steps, which is the \
              property an acceptance test exists to pin."
)]
#[tokio::test]
async fn a_relayed_takeaway_order_is_charged_at_the_counter() {
    let store = a_store().await;
    let intake = EdgeOrderIn::new(
        Arc::clone(&store.edge),
        Arc::clone(&store.queue),
        pos_edge::system_device_id(store_id()),
    );

    let accepted = intake
        .submit(&InboundOrder {
            external_reference: ExternalReference::parse("COUNTER-1").expect("a reference"),
            sales_channel: Open::from_known(SalesChannel::Takeaway),
            store_id: store_id(),
            table_id: None,
            subject_id: None,
            vendor_id: None,
            lines: vec![InboundOrderLine {
                menu_item_id: MenuItemId::new(Ulid::from_u128(ITEM)),
                quantity: Quantity::ONE,
                modifier_menu_item_ids: Vec::new(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_edge::SystemClock.now(),
        })
        .await
        .expect("the store accepts a relayed counter order");

    // The cashier finds the order the only way they can: the counter's list. A relayed order is on
    // no floor plan, so without this route they would have to be *told* the ULID — which is the
    // one thing an operator can never be expected to type.
    let (status, listed) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/orders/open",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the counter list route is mounted");
    let orders = listed.as_array().expect("a list of orders");
    assert_eq!(orders.len(), 1, "the relayed order is waiting: {listed}");
    let waiting = &orders[0];
    assert_eq!(
        waiting["queue_number"], 1,
        "showing the number the counter shouted, read from the same authority intake allocated \
         from — not a fresh one this route minted"
    );
    assert_eq!(
        waiting["total_due"]["amount_minor"], WITH_TAX,
        "and what is owed, with tax"
    );
    assert_eq!(
        waiting["items"][0]["display_name"], "Margherita",
        "and what it is, so a cashier recognises it: {waiting}"
    );
    assert!(
        waiting["bill_id"].is_null(),
        "no bill open on it yet, so the screen opens one rather than resuming"
    );
    let order_id = waiting["order_id"]
        .as_str()
        .expect("the list names the order to bill")
        .to_owned();
    assert_eq!(
        order_id,
        accepted.order_id.to_string(),
        "and it is the order intake accepted"
    );

    // The cashier reads what is owed before taking money, from the order-keyed check — the
    // table-keyed one cannot answer for an order that sits on no table.
    let (status, check) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        &format!("/api/orders/{order_id}/check"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the counter check route is mounted");
    assert_eq!(
        check["total_due"]["amount_minor"], WITH_TAX,
        "the till shows the store's own figure with tax, not the ex-tax intake total"
    );

    // Open the bill on the order. Nothing here mentions a table.
    let (status, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/bill"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a tableless order takes a bill");
    assert_eq!(bill["state"], "BILL_STATE_OPEN");
    assert!(
        bill["table_state"].is_null(),
        "no table state is reported, because there is no table: {bill}"
    );
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();

    // And settle it in cash, exactly. The receipt number comes off the same gapless per-store
    // counter a dine-in sale draws on (ADR-0025) — a counter sale is not a second ledger.
    let (status, settled) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/bills/{bill_id}/settle"),
        Some(json!({
            "payments": [{
                "method": "PAYMENT_METHOD_CASH",
                "tendered": vnd(WITH_TAX),
                "applied_to_bill": vnd(WITH_TAX),
            }]
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the counter sale settles: {settled}"
    );
    assert_eq!(settled["state"], "BILL_STATE_SETTLED");
    assert_eq!(settled["receipt_number"], 1);
    assert_eq!(settled["total_due"]["amount_minor"], WITH_TAX);
    assert!(
        settled["table_state"].is_null(),
        "and cycles no table on the way out"
    );

    // Settled, it leaves the counter list — otherwise every paid order of the day would pile up in
    // front of the next customer's.
    let (status, after) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/orders/open",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after.as_array().map(Vec::len),
        Some(0),
        "a paid order is off the counter list: {after}"
    );

    // A second bill on the same order is refused. On the floor the table state machine used to do
    // this by accident; on the counter there is no table, so the order index is the only thing
    // between one receipt and two for one meal.
    let (status, refused) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/bill"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "one order, one bill: {refused}"
    );
}

/// A counter starts its own order, adds a line the edge prices, and charges it (ADR-0146, F12).
///
/// Until now a store without tables could charge an order somebody else started — the relay's —
/// and could not start one: the only command that opened an order at the till was `seat`.
#[tokio::test]
async fn a_walk_in_is_started_priced_and_charged_at_the_counter() {
    let store = a_store().await;
    let (status, opened) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/orders",
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "the counter opens an order: {opened}"
    );
    assert_eq!(
        opened["queue_number"], 1,
        "and the guest is called by the day's first number"
    );
    let order_id = opened["order_id"]
        .as_str()
        .expect("the new order's id")
        .to_owned();

    // The till sends what the guest chose and no price; the edge prices it from its price book.
    let (status, line) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/lines"),
        Some(json!({
            "menu_item_id": MenuItemId::new(Ulid::from_u128(ITEM)),
            "quantity": Quantity::ONE,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a line joins the order: {line}");
    assert_eq!(line["order_id"], order_id);

    let (status, listed) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/orders/open",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let waiting = &listed.as_array().expect("a list")[0];
    assert_eq!(waiting["order_id"], order_id);
    assert_eq!(
        waiting["queue_number"], 1,
        "the list shows the number the counter called"
    );
    assert_eq!(waiting["total_due"]["amount_minor"], WITH_TAX);

    let (status, bill) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/bill"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bill}");
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();

    // A bill is open: a line added now would not be on it, so it is refused.
    let (status, late) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{order_id}/lines"),
        Some(json!({
            "menu_item_id": MenuItemId::new(Ulid::from_u128(ITEM)),
            "quantity": Quantity::ONE,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{late}");

    let (status, settled) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/bills/{bill_id}/settle"),
        Some(json!({
            "payments": [{
                "method": "PAYMENT_METHOD_CASH",
                "tendered": vnd(WITH_TAX),
                "applied_to_bill": vnd(WITH_TAX),
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{settled}");
    let (_, after) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/orders/open",
        None,
    )
    .await;
    assert_eq!(
        after.as_array().map(Vec::len),
        Some(0),
        "paid, it leaves the list"
    );
}

/// What the store's one item comes to eaten in, at 10%, and taken away, at 8%, on
/// [`a_counter_whose_node_is`].
const EATEN_IN: i64 = 165_000;
const TAKEN_AWAY: i64 = 162_000;

/// A store that taxes a meal eaten in at 10% and one taken away at 8%, as Japan does, so what a
/// walk-in owes says which channel it opened on; its `counter` node is `node` (ADR-0160 decision 2).
async fn a_counter_whose_node_is(node: Value) -> Store {
    a_store_where(|session| {
        let class = EdgeSession::standard_tax_class();
        let mut session = session.with_tax_rates(
            TaxRateTable::new()
                .with(class, SalesChannel::DineIn, TaxRate::from_percent(10))
                .with(class, SalesChannel::Takeaway, TaxRate::from_percent(8)),
        );
        session.counter = serde_json::from_value(node).expect("a counter node");
        session
    })
    .await
}

/// Opens a walk-in at the counter with `body`, adds the store's one item, and answers what the
/// counter list says the walk-in owes.
async fn a_walk_in_owes(store: &Store, body: Value) -> Value {
    let (status, opened) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/orders",
        Some(body),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{opened}");
    let order_id = opened["order_id"].clone();
    let (status, line) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/orders/{}/lines", order_id.as_str().expect("an id")),
        Some(json!({
            "menu_item_id": MenuItemId::new(Ulid::from_u128(ITEM)),
            "quantity": Quantity::ONE,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{line}");
    let listed = read(store, "/api/orders/open").await;
    listed
        .as_array()
        .and_then(|orders| orders.iter().find(|order| order["order_id"] == order_id))
        .map(|order| order["total_due"]["amount_minor"].clone())
        .expect("the walk-in is on the counter list")
}

/// A store that sets no walk-in channel opens a walk-in for takeaway, as every counter did, and
/// tells the till so with its price book (ADR-0160 decision 2).
#[tokio::test]
async fn a_walk_in_is_taken_away_where_the_store_sets_no_walk_in_channel() {
    let store = a_counter_whose_node_is(json!({})).await;
    assert_eq!(a_walk_in_owes(&store, json!({})).await, TAKEN_AWAY);
    assert_eq!(
        read(&store, "/api/menu").await["walk_in_channel"],
        "WALK_IN_CHANNEL_TAKEAWAY"
    );
}

/// A store whose walk-ins are eaten in opens them dine-in, and taxes them at the dine-in rate.
#[tokio::test]
async fn a_store_whose_walk_ins_are_eaten_in_opens_them_dine_in_and_taxes_them_so() {
    let store =
        a_counter_whose_node_is(json!({ "walk_in_channel": "WALK_IN_CHANNEL_DINE_IN" })).await;
    assert_eq!(a_walk_in_owes(&store, json!({})).await, EATEN_IN);
    assert_eq!(
        read(&store, "/api/menu").await["walk_in_channel"],
        "WALK_IN_CHANNEL_DINE_IN"
    );
    assert_eq!(
        read(&store, "/api/orders/live").await[0]["sales_channel"],
        "SALES_CHANNEL_DINE_IN",
        "a till that reloads on the walk-in reads its channel"
    );
}

/// A store that asks each guest opens a walk-in the till names no channel for as takeaway. The till
/// names the guest's answer there, so only a till from before the setting names none, and it gets
/// the takeaway order it always opened.
#[tokio::test]
async fn a_store_that_asks_opens_a_walk_in_named_no_channel_for_takeaway() {
    let store = a_counter_whose_node_is(json!({ "walk_in_channel": "WALK_IN_CHANNEL_ASK" })).await;
    assert_eq!(a_walk_in_owes(&store, json!({})).await, TAKEN_AWAY);
    assert_eq!(
        read(&store, "/api/menu").await["walk_in_channel"],
        "WALK_IN_CHANNEL_ASK"
    );
}

/// A channel the till names wins over the store's walk-in channel, whichever way round.
#[tokio::test]
async fn a_channel_the_till_names_wins_over_the_stores_walk_in_channel() {
    let eats_in =
        a_counter_whose_node_is(json!({ "walk_in_channel": "WALK_IN_CHANNEL_DINE_IN" })).await;
    let named = json!({ "channel": "SALES_CHANNEL_TAKEAWAY" });
    assert_eq!(a_walk_in_owes(&eats_in, named).await, TAKEN_AWAY);
    let asks = a_counter_whose_node_is(json!({ "walk_in_channel": "WALK_IN_CHANNEL_ASK" })).await;
    let named = json!({ "channel": "SALES_CHANNEL_DINE_IN" });
    assert_eq!(a_walk_in_owes(&asks, named).await, EATEN_IN);
}

/// A walk-in channel nobody can read, from a newer release or not a token at all, is takeaway.
#[tokio::test]
async fn a_walk_in_channel_nobody_can_read_is_takeaway() {
    for node in [
        json!({ "walk_in_channel": "WALK_IN_CHANNEL_DRIVE_THROUGH" }),
        json!({ "walk_in_channel": 1 }),
    ] {
        let store = a_counter_whose_node_is(node.clone()).await;
        assert_eq!(
            a_walk_in_owes(&store, json!({})).await,
            TAKEN_AWAY,
            "{node}"
        );
        assert_eq!(
            read(&store, "/api/menu").await["walk_in_channel"],
            "WALK_IN_CHANNEL_TAKEAWAY",
            "{node}"
        );
    }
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

/// The till learns the two published facts it has to obey: whether the store takes tips, and which
/// tender it accepts.
///
/// Before this, both were live in `EdgeSession` and read by nobody. The consequences were not
/// symmetric. `accepted_tender` made the till offer a method the edge would refuse, so a cash-only
/// store's refusal landed as a `400` in front of the guest. Tips were worse than a bad refusal:
/// with no entry field anywhere in the till, `tip_amount` was zero on **every** payment a real
/// store took, whatever the capability said — the domain half shipped and the operator half did
/// not.
///
/// Read through the composed router rather than by calling the handler, because the question is
/// whether the shipped binary serves them.
#[tokio::test]
async fn the_till_is_told_whether_the_store_takes_tips_and_what_tender_it_accepts() {
    let store = a_store().await;
    let (status, menu) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/menu",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // `bootstrap()` turns Tips on (pos-core `capability.rs`), so this store takes them and the till
    // is told so. The false case is the one below.
    assert_eq!(
        menu["tips_enabled"],
        Value::Bool(true),
        "the till must be told whether a tip is even allowed"
    );
    // No `tender` node published, so nothing is restricted — and `null` says exactly that, rather
    // than listing all seven methods. A store that restricts nothing keeps accepting a method added
    // to the enum later without a config change.
    assert_eq!(
        menu["accepted_tender"],
        Value::Null,
        "an unrestricted store publishes no list, and null is not an empty list"
    );
}

/// And the false case, which is the one that matters: a store with tips off says so, so the till
/// shows no tip entry instead of offering something `decide_bill` will refuse.
#[tokio::test]
async fn a_store_with_tips_off_tells_the_till_not_to_ask_for_one() {
    let store = a_store_without_tips().await;
    let (status, menu) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/menu",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        menu["tips_enabled"],
        Value::Bool(false),
        "with the capability off the till is told there is no tip to take"
    );
}

/// The till is told the store's tip keys (ADR-0160 decision 2): five, ten and fifteen percent until
/// the store sets its own, and then its own, in order, with a key it set to `0` left out.
#[tokio::test]
async fn the_till_is_told_the_stores_tip_keys_in_order_without_the_ones_it_hid() {
    let unset = read(&a_store().await, "/api/menu").await;
    assert_eq!(unset["tip_percents"], json!([5, 10, 15]));

    let store = a_store_where(|mut session| {
        session.tender_keys.first_tip_percent = Some(10);
        session.tender_keys.second_tip_percent = Some(0);
        session.tender_keys.third_tip_percent = Some(20);
        session
    })
    .await;
    assert_eq!(
        read(&store, "/api/menu").await["tip_percents"],
        json!([10, 20])
    );
}

/// The till is told how many guests the store's even split offers (ADR-0160 decision 2): six until
/// the store sets its own, and then its own.
#[tokio::test]
async fn the_till_is_told_how_many_ways_the_store_splits_a_bill_evenly() {
    let unset = read(&a_store().await, "/api/menu").await;
    assert_eq!(unset["split_ways_max"], json!(6));

    let store = a_store_where(|mut session| {
        session.tender_keys.split_ways_max = Some(12);
        session
    })
    .await;
    assert_eq!(read(&store, "/api/menu").await["split_ways_max"], json!(12));
}

/// The till reads a channel's own price book by naming it (ADR-0066), so the counter's buttons
/// show the takeaway price its lines are charged at. With no channel named the route serves the
/// store's own, as it always has, and a channel the edge does not know is refused.
#[tokio::test]
async fn the_menu_read_serves_the_price_book_of_the_channel_it_names() {
    let takeaway = MenuCatalog::new().with(MenuEntry::new(
        MenuItemId::new(Ulid::from_u128(ITEM)),
        DisplayName::new("Margherita"),
        vnd(140_000),
        EdgeSession::standard_tax_class(),
    ));
    let book = MenuBook::new()
        .with(SalesChannel::DineIn, catalog())
        .with(SalesChannel::Takeaway, takeaway);
    let store = a_store_where(|session| session.with_menu_book(book)).await;
    let price_of = |menu: &Value| menu["items"][0]["unit_price"]["amount_minor"].clone();

    let own = read(&store, "/api/menu").await;
    assert_eq!(price_of(&own), UNIT_PRICE, "the store's own channel");
    let counter = read(&store, "/api/menu?channel=SALES_CHANNEL_TAKEAWAY").await;
    assert_eq!(price_of(&counter), 140_000, "takeaway's own price");

    for unknown in ["SALES_CHANNEL_SPACESHIP", "SALES_CHANNEL_UNSPECIFIED"] {
        let (status, body) = send(
            store.app.clone(),
            Some(&store.token),
            "GET",
            &format!("/api/menu?channel={unknown}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{unknown}: {body}");
    }
}

/// A paired device with nobody signed in may sign someone in, and may do nothing else.
///
/// The split is the whole point of the two-gate design (ADR-0084): a till at the start of a shift
/// has a valid device token and no actor, and must not be able to sell under a forged one.
#[tokio::test]
async fn a_paired_device_with_no_one_signed_in_can_only_sign_in() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(703));

    // Sign the person out again, leaving the device paired but empty-handed.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-out",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the sign-out route is mounted, and has nothing to say back"
    );

    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a paired but signed-out device is refused a command, not merely unauthorised"
    );

    // And the way back in is open.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the device can sign someone back in"
    );
}

const ROLE_A: &str = "01J00000000000000000000R01";
const ROLE_B: &str = "01J00000000000000000000R02";

/// The session read tells the till what the signed-in person may do, and whether the store enforces
/// it ([ADR-0158](../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 6),
/// so the till can hide a control and ask for an approver before it sends.
#[tokio::test]
async fn the_session_read_says_what_the_signed_in_person_may_do() {
    let store = a_store_where(|mut session| {
        session.permissions_enforced = true;
        session.staff.insert_with_roles(
            STAFF_CODE,
            StaffAuth {
                employee_id: Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(11))),
                permissions: PermissionSet::EMPTY
                    .with(Permission::ManageTables)
                    .with(Permission::AddLine),
                permissions_with_approval: PermissionSet::EMPTY.with(Permission::VoidFiredLine),
                discount_ceiling: None,
                pin_phc: Some(hash_of(STAFF_PIN)),
            },
            RoleIds::from_published(&[ROLE_B.to_owned(), ROLE_A.to_owned()]),
        );
        session
    })
    .await;

    let session = read(&store, "/api/session").await;
    assert_eq!(session["signed_in"], json!(true));
    assert_eq!(session["permissions_enforced"], json!(true));
    assert_eq!(
        session["permissions"],
        json!(["sales.line.add", "sales.table.manage"]),
        "what the person holds directly, sorted"
    );
    assert_eq!(
        session["permissions_with_approval"],
        json!(["sales.line.void_fired"])
    );
    // And which roles they hold, sorted, for the till to choose its screens by (ADR-0213).
    assert_eq!(session["role_ids"], json!([ROLE_A, ROLE_B]));

    // Signed out, the lists are empty and the switch is still said.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-out",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let signed_out = read(&store, "/api/session").await;
    assert_eq!(signed_out["signed_in"], json!(false));
    assert_eq!(signed_out["permissions_enforced"], json!(true));
    assert_eq!(signed_out["permissions"], json!([]));
    assert_eq!(signed_out["role_ids"], json!([]));
}

/// The session read tells the till when it locks (ADR-0160): the store's `idle_lock_seconds`,
/// whoever is signed in, and `0` — never — where the store publishes none, as every till ran before.
#[tokio::test]
async fn the_session_read_says_when_the_till_locks() {
    let store = a_store_where(|session| session).await;
    let session = read(&store, "/api/session").await;
    assert_eq!(
        session["idle_lock_seconds"],
        json!(0),
        "a store that sets none never locks"
    );

    let mut locking = (*store.edge.session()).clone();
    locking.session_settings = pos_proto::session::PublishedSession {
        idle_lock_seconds: Some(120),
        ..pos_proto::session::PublishedSession::default()
    };
    store.edge.apply_session(locking);
    let session = read(&store, "/api/session").await;
    assert_eq!(session["signed_in"], json!(true));
    assert_eq!(session["idle_lock_seconds"], json!(120));

    // Signed out, the till still learns it: the lock is the store's, not the person's.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-out",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let signed_out = read(&store, "/api/session").await;
    assert_eq!(signed_out["signed_in"], json!(false));
    assert_eq!(signed_out["idle_lock_seconds"], json!(120));
}

/// The session read tells the Shift screen what float to fill in (ADR-0160 decision 2): the
/// store's `shift.opening_float_minor`, whoever is signed in, and `0` — nothing — where the store
/// publishes none, as every Shift screen opened before.
#[tokio::test]
async fn the_session_read_says_what_float_the_shift_screen_fills_in() {
    let store = a_store_where(|session| session).await;
    let session = read(&store, "/api/session").await;
    assert_eq!(
        session["opening_float_minor"],
        json!(0),
        "a store that sets none fills in nothing"
    );

    let mut floated = (*store.edge.session()).clone();
    floated.shift = pos_proto::shift::PublishedShift {
        opening_float_minor: Some(500_000),
        ..pos_proto::shift::PublishedShift::default()
    };
    store.edge.apply_session(floated);
    let session = read(&store, "/api/session").await;
    assert_eq!(session["signed_in"], json!(true));
    assert_eq!(session["opening_float_minor"], json!(500_000));
}

/// The PIN lockout counts against the store's own numbers from its `session` node
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)),
/// read from the live configuration at each attempt: a number published while the store trades
/// applies from the next attempt, with no restart.
#[tokio::test]
async fn sign_in_locks_out_after_the_stores_own_number_of_wrong_pins() {
    let store = a_store_where(|session| session).await;
    let wrong = || {
        post(
            store.app.clone(),
            Some(&store.token),
            "/api/session/sign-in",
            Some(json!({ "code": STAFF_CODE, "pin": "1357" })),
        )
    };

    // Nothing published: five attempts, as every store had.
    let (status, refused) = wrong().await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(refused, json!({ "outcome": "wrong", "remaining": 4 }));

    // The console publishes three. The one failure already counted is weighed against it.
    let mut strict = (*store.edge.session()).clone();
    strict.session_settings = pos_proto::session::PublishedSession {
        lockout_attempts: Some(3),
        lockout_minutes: Some(10),
        ..pos_proto::session::PublishedSession::default()
    };
    store.edge.apply_session(strict);

    let (_, refused) = wrong().await;
    assert_eq!(refused, json!({ "outcome": "wrong", "remaining": 1 }));
    let (status, locked) = wrong().await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        locked["outcome"],
        json!("locked_out"),
        "the third wrong PIN locks the badge out"
    );

    // Locked for the store's ten minutes, and the right PIN does not get through meanwhile.
    let until = locked["locked_until_ms"].as_i64().expect("an instant");
    let now = pos_edge::SystemClock.now().as_milliseconds_since_epoch();
    assert!(
        (9 * 60_000..=10 * 60_000).contains(&(until - now)),
        "locked for ten minutes from now, not five: {until} - {now}"
    );
    let (status, still) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(still["outcome"], json!("locked_out"));
}

/// A store with a manager — somebody who may manage devices — signed in on its one device.
async fn a_store_with_a_manager_signed_in() -> Store {
    const MANAGER_CODE: &str = "M01";
    let store = a_store_where(|mut session| {
        session.staff.insert(
            MANAGER_CODE,
            StaffAuth {
                employee_id: Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(12))),
                permissions: PermissionSet::EMPTY.with(Permission::ManageDevices),
                permissions_with_approval: PermissionSet::EMPTY,
                discount_ceiling: None,
                pin_phc: Some(hash_of(STAFF_PIN)),
            },
        );
        session
    })
    .await;
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-in",
        Some(json!({ "code": MANAGER_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the manager signs in");
    store
}

/// Retiring a device is reachable on the composed router, and a retired token stops working
/// immediately (ADR-0091). Retiring needs a signed-in person who may manage devices (ADR-0158
/// decision 8), so a manager signs in first.
#[tokio::test]
async fn a_revoked_device_is_refused_by_the_composed_edge() {
    let store = a_store_with_a_manager_signed_in().await;

    let (status, devices) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the devices route is mounted");
    assert_eq!(devices["devices"], 1, "one device is paired");
    // O1: the list, not just the count — `revoke` takes a device id, and this is the only surface
    // that hands one out. The caller's own row is marked so an operator does not retire the tablet
    // in their hand while looking for the one that walked out.
    let paired = devices["paired"]
        .as_array()
        .expect("the paired devices are listed");
    assert_eq!(paired.len(), 1, "the one paired device is named");
    assert_eq!(
        paired[0]["this_device"], true,
        "the requesting device is marked as itself"
    );
    assert!(
        paired[0]["device_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty()),
        "the device id is what revoke takes back"
    );
    assert!(
        paired[0]["paired_at_ms"].as_i64().is_some(),
        "and when it paired, which is how an operator tells the tills apart"
    );

    // Retiring by id is the ordinary path: name the lost tablet, leave everyone else trading.
    let this_device = paired[0]["device_id"]
        .as_str()
        .expect("a device id")
        .to_owned();
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/revoke",
        Some(json!({ "device_id": "00000000000000000000000000" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "revoking a device that is not paired is a no-op, not an error"
    );
    let (status, devices) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "this device is untouched");
    assert_eq!(
        devices["paired"][0]["device_id"], this_device,
        "retiring a stranger did not retire the caller"
    );

    // Break glass: retire every device.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/revoke",
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the revoke route is mounted"
    );

    let (status, _) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the retired token stops working at once"
    );
}

/// Pairs a second device on `store` the way a till is paired — the signed-in manager mints a code
/// and the new device redeems it — and returns its token. Nobody signs in on it.
async fn a_second_device(store: &Store) -> String {
    let (status, minted) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/codes",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the manager mints a code");
    let code = Some(json!({ "code": minted["code"] }));
    let (_, paired) = post(store.app.clone(), None, "/api/pair", code).await;
    paired["device_token"]
        .as_str()
        .expect("the code pairs a second device")
        .to_owned()
}

/// Asks POS Station's token probe, `GET /api/pair/this_device`, with `token`.
async fn probe(store: &Store, token: &str) -> (StatusCode, Value) {
    send(
        store.app.clone(),
        Some(token),
        "GET",
        "/api/pair/this_device",
        None,
    )
    .await
}

/// POS Station's token probe answers for the calling token alone, with nobody signed in
/// ([ADR-0158](../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 8,
/// step 1).
///
/// Two devices are paired and nobody signs in on the second. Each probe names its caller and no
/// other device, which is what lets the list be gated later without taking away a Station's way to
/// ask about itself. The second device's `200` shows the probe is not behind the signed-in gate on
/// the composed edge, where it would answer `403`.
#[tokio::test]
async fn the_token_probe_answers_for_the_caller_alone_with_nobody_signed_in() {
    let store = a_store_with_a_manager_signed_in().await;
    let second_token = a_second_device(&store).await;

    // Each device's id and pairing instant, from the list.
    let (_, devices) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    let rows = devices["paired"]
        .as_array()
        .expect("the devices are listed");
    assert_eq!(rows.len(), 2, "two devices are paired");
    let row = |this_device: bool| {
        rows.iter()
            .find(|row| row["this_device"] == this_device)
            .expect("each device has a row")
    };
    let (first_row, second_row) = (row(true), row(false));

    for (token, own, other) in [
        (store.token.as_str(), first_row, second_row),
        (second_token.as_str(), second_row, first_row),
    ] {
        let (status, answer) = probe(&store, token).await;
        assert_eq!(status, StatusCode::OK, "accepted, signed in or not");
        let fields: Vec<&str> = answer
            .as_object()
            .expect("a JSON object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            fields,
            ["accepted", "device_id", "pair_time"],
            "the caller and nothing else"
        );
        assert_eq!(answer["accepted"], true);
        assert_eq!(answer["device_id"], own["device_id"], "the caller's own id");
        let pair_time: pos_proto::time::Timestamp = answer["pair_time"]
            .as_str()
            .and_then(|text| text.parse().ok())
            .expect("pair_time is RFC 3339");
        assert_eq!(
            Some(pair_time.as_milliseconds_since_epoch()),
            own["paired_at_ms"].as_i64(),
            "the instant the list gives for the same device"
        );
        let other_id = other["device_id"].as_str().expect("a device id");
        assert!(
            !answer.to_string().contains(other_id),
            "no other device: {answer}"
        );
    }
}

/// The probe refuses `401` a token the edge never issued, well-formed or not, and one it retired —
/// at once, and without touching the device that retired it.
#[tokio::test]
async fn the_token_probe_refuses_an_unknown_or_retired_token() {
    let store = a_store_with_a_manager_signed_in().await;
    let second_token = a_second_device(&store).await;

    for unknown in ["0123456789abcdef0123456789abcdef", "not-a-token"] {
        assert_eq!(
            probe(&store, unknown).await.0,
            StatusCode::UNAUTHORIZED,
            "{unknown} is refused"
        );
    }

    let (_, answer) = probe(&store, &second_token).await;
    let retire = Some(json!({ "device_id": answer["device_id"] }));
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/revoke",
        retire,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the manager retires the second device"
    );
    assert_eq!(
        probe(&store, &second_token).await.0,
        StatusCode::UNAUTHORIZED,
        "a retired token"
    );
    assert_eq!(
        probe(&store, &store.token).await.0,
        StatusCode::OK,
        "the device that retired it"
    );
}
