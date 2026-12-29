// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A request sent twice with one `idempotency-key` is carried out once
//! ([ADR-0354](../../../docs/adr/0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md)),
//! over the router the store serves.

use std::num::NonZeroU32;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt as _;
use pos_core::permission::PermissionSet;
use pos_edge::pairing::Minter;
use pos_edge::{
    Edge, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, Pairing, Sessions, StaffAuth,
    StaffRoster, StoreIdentity, SystemClock,
};
use pos_fakes::{FakePaymentTerminal, FakeStore, fresh_request_key};
use pos_ports::event_store::{EventQuery, EventStore as _};
use pos_proto::ClockSource as _;
use pos_proto::SalesChannel;
use pos_proto::ids::{EmployeeId, MenuItemId, StoreId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use tower::ServiceExt as _;

const KEY: &str = "one-act-0123456789";

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(3))
}

fn table(n: u128) -> String {
    Ulid::from_u128(700 + n).to_string()
}

fn vnd(minor: i64) -> Value {
    json!({ "currency_code": "VND", "amount_minor": minor })
}

fn staff(id: u128, pin: &str) -> StaffAuth {
    use argon2::password_hash::PasswordHasher as _;
    StaffAuth {
        employee_id: Some(EmployeeId::new(Ulid::from_u128(id))),
        permissions: PermissionSet::default(),
        permissions_with_approval: PermissionSet::EMPTY,
        discount_ceiling: None,
        pin_phc: Some(
            argon2::Argon2::default()
                .hash_password_with_salt(pin.as_bytes(), b"a-fixed-test-slt")
                .expect("hash")
                .to_string(),
        ),
    }
}

/// An answer: its status, its headers and its body.
type Answer = (StatusCode, HeaderMap, Vec<u8>);

fn reason(answer: &Answer) -> &str {
    let reason = answer.1.get("pos-error-reason");
    reason.map_or("", |reason| reason.to_str().expect("text"))
}

fn json_of(answer: &Answer) -> Value {
    serde_json::from_slice(&answer.2).expect("a JSON answer")
}

struct Store {
    app: Router,
    log: FakeStore,
    terminal: FakePaymentTerminal,
    pairing: Arc<Pairing>,
}

impl Store {
    fn open() -> Self {
        Self::on(FakeStore::new(), Arc::new(Pairing::new()))
    }

    /// A store server over `log`, with the devices `pairing` knows.
    fn on(log: FakeStore, pairing: Arc<Pairing>) -> Self {
        let class = EdgeSession::standard_tax_class();
        let mut roster = StaffRoster::new();
        roster.insert("C01", staff(11, "2468"));
        roster.insert("C02", staff(12, "1357"));
        let session = EdgeSession::bootstrap()
            .with_staff(roster)
            .with_menu(MenuCatalog::new().with(MenuEntry::new(
                MenuItemId::new(Ulid::from_u128(500)),
                DisplayName::new("Fake dish"),
                Money::new(CurrencyCode::VND, 150_000),
                class,
            )))
            .with_tax_rates(TaxRateTable::new().with(
                class,
                SalesChannel::DineIn,
                TaxRate::from_percent(10),
            ));
        let terminal = FakePaymentTerminal::new();
        let edge = Edge::new(
            log.clone(),
            StoreIdentity::for_store(store_id()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seeds")
        .with_card_terminal(terminal.clone());
        edge.keep_request_secret([7; pos_edge::app::REQUEST_SECRET_BYTES]);
        let app = pos_edge::http::domain_router(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new()),
            pos_edge::print_queue::InMemoryPrintQueue::new(),
            pos_edge::print_wake::SharedPrintWake::new(),
            Arc::clone(&pairing),
            Arc::new(Sessions::new()),
            &Arc::new(pos_edge::origins::Origins::new()),
        );
        Self {
            app,
            log,
            terminal,
            pairing,
        }
    }

    /// Pairs a device and signs the person with `code` and `pin` in on it. Its token.
    async fn device(&self, code: &str, pin: &str) -> String {
        let now = SystemClock.now();
        let (pair, _) = self.pairing.mint(now, Minter::Boot).expect("a code");
        let paired = self.pairing.redeem(&pair, now).await.expect("redeems");
        let token = paired.token().expect("a device").as_str().to_owned();
        self.sign_in(&token, code, pin).await;
        token
    }

    async fn sign_in(&self, token: &str, code: &str, pin: &str) {
        let body = json!({ "code": code, "pin": pin });
        let answer = self.post(token, "/api/session/sign-in", None, &body).await;
        assert_eq!(answer.0, StatusCode::OK);
    }

    async fn post(&self, token: &str, path: &str, key: Option<&str>, body: &Value) -> Answer {
        let mut request = Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json");
        if let Some(key) = key {
            request = request.header("idempotency-key", key);
        }
        let request = request
            .body(Body::from(body.to_string()))
            .expect("a request");
        let response = self.app.clone().oneshot(request).await.expect("answers");
        let (parts, body) = response.into_parts();
        let body = body.collect().await.expect("a body").to_bytes();
        (parts.status, parts.headers, body.to_vec())
    }

    /// Seats table `n`, sells one dish of 165,000 with tax and opens its bill. The bill's id.
    async fn a_bill(&self, token: &str, n: u128) -> String {
        let table = table(n);
        let line = json!({
            "menu_item_id": Ulid::from_u128(500).to_string(), "display_name": "Fake dish",
            "quantity": { "milli": 1_000 }, "unit_price": vnd(150_000), "line_total": vnd(150_000),
            "tax_class_id": EdgeSession::standard_tax_class(),
            "tax_rate": { "numerator": 1_000, "denominator": 10_000 },
        });
        for (path, body) in [("seat", json!({})), ("lines", line)] {
            let path = format!("/api/tables/{table}/{path}");
            let answer = self
                .post(token, &path, Some(&fresh_request_key()), &body)
                .await;
            assert!(answer.0.is_success(), "{path}: {}", reason(&answer));
        }
        let path = format!("/api/tables/{table}/bill");
        let answer = self
            .post(token, &path, Some(&fresh_request_key()), &json!({}))
            .await;
        let bill = json_of(&answer);
        bill["bill_id"].as_str().expect("a bill").to_owned()
    }

    async fn events(&self) -> usize {
        let page = EventQuery::first(store_id(), NonZeroU32::new(1_000).expect("positive"));
        self.log.read(&page).await.expect("reads").len()
    }
}

fn cash(minor: i64) -> Value {
    json!({ "payments": [{
        "method": "PAYMENT_METHOD_CASH", "tendered": vnd(minor), "applied_to_bill": vnd(minor),
        "change_given": vnd(0), "tip_amount": vnd(0),
    }] })
}

#[tokio::test]
async fn a_settle_sent_twice_settles_once_and_answers_the_same() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let bill = store.a_bill(&till, 1).await;
    let path = format!("/api/bills/{bill}/settle");
    let first = store.post(&till, &path, Some(KEY), &cash(165_000)).await;
    assert_eq!(first.0, StatusCode::OK, "{}", reason(&first));
    assert!(!first.1.contains_key("idempotency-replayed"));
    let written = store.events().await;

    // And after a restart, which only the ledger and the kept secret remember it across.
    let restarted = Store::on(store.log.clone(), Arc::clone(&store.pairing));
    restarted.sign_in(&till, "C01", "2468").await;
    for store in [&store, &restarted] {
        let again = store.post(&till, &path, Some(KEY), &cash(165_000)).await;
        assert_eq!((again.0, &again.2), (first.0, &first.2));
        assert_eq!(again.1["idempotency-replayed"], "true");
        assert_eq!(again.1["content-type"], first.1["content-type"]);
        assert_eq!(store.events().await, written, "nothing more is written");
    }
}

#[tokio::test]
async fn a_key_belongs_to_one_request_of_one_person_on_one_device() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let seat = format!("/api/tables/{}/seat", table(1));
    let first = store.post(&till, &seat, Some(KEY), &json!({})).await;
    assert!(first.0.is_success(), "{}", reason(&first));
    let written = store.events().await;

    let other_table = format!("/api/tables/{}/seat", table(2));
    let other_device = store.device("C01", "2468").await;
    for (token, path, body) in [
        (&till, &other_table, json!({})),
        (&till, &seat, json!({ "guest_count": 4 })),
        (&other_device, &seat, json!({})),
    ] {
        let answer = store.post(token, path, Some(KEY), &body).await;
        assert_eq!(answer.0, StatusCode::UNPROCESSABLE_ENTITY, "{path} {body}");
        assert_eq!(reason(&answer), "IDEMPOTENCY_KEY_REUSED");
    }
    store.sign_in(&till, "C02", "1357").await;
    let answer = store.post(&till, &seat, Some(KEY), &json!({})).await;
    assert_eq!(reason(&answer), "IDEMPOTENCY_KEY_REUSED", "another person");
    assert_eq!(store.events().await, written);
}

#[tokio::test]
async fn a_refusal_that_wrote_nothing_leaves_the_key_free() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let bill = store.a_bill(&till, 1).await;
    let path = format!("/api/bills/{bill}/settle");
    let short = store.post(&till, &path, Some(KEY), &cash(1_000)).await;
    assert!(short.0.is_client_error());
    let right = store.post(&till, &path, Some(KEY), &cash(165_000)).await;
    assert_eq!(right.0, StatusCode::OK, "{}", reason(&right));
}

#[tokio::test]
async fn a_card_sent_again_asks_the_terminal_once() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let bill = store.a_bill(&till, 1).await;
    let path = format!("/api/bills/{bill}/card");
    let body = json!({ "amount": vnd(165_000) });
    let first = store.post(&till, &path, Some(KEY), &body).await;
    assert!(first.0.is_success(), "{}", reason(&first));
    let again = store.post(&till, &path, Some(KEY), &body).await;
    assert_eq!((again.0, &again.2), (first.0, &first.2));
    assert_eq!(store.terminal.authorisation_count(), 1);
}

#[tokio::test]
async fn two_sent_at_once_are_carried_out_once() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let bill = store.a_bill(&till, 1).await;
    let path = format!("/api/bills/{bill}/card");
    let body = json!({ "amount": vnd(165_000) });
    let (one, two) = tokio::join!(
        store.post(&till, &path, Some(KEY), &body),
        store.post(&till, &path, Some(KEY), &body),
    );
    assert!(
        [&one, &two].iter().any(|answer| answer.0.is_success()),
        "one is carried out"
    );
    for answer in [&one, &two] {
        assert!(
            answer.0.is_success() || reason(answer) == "REQUEST_IN_PROGRESS",
            "{}",
            reason(answer)
        );
    }
    assert_eq!(store.terminal.authorisation_count(), 1);
}

#[tokio::test]
async fn a_key_that_is_not_one_is_refused() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let seat = format!("/api/tables/{}/seat", table(1));
    let written = store.events().await;
    let answer = store.post(&till, &seat, Some("short"), &json!({})).await;
    assert_eq!(answer.0, StatusCode::BAD_REQUEST);
    assert_eq!(store.events().await, written);
}

#[tokio::test]
async fn a_money_or_create_request_with_no_key_is_refused_and_writes_nothing() {
    let store = Store::open();
    let till = store.device("C01", "2468").await;
    let bill = store.a_bill(&till, 1).await;
    let written = store.events().await;
    let settle = format!("/api/bills/{bill}/settle");
    let answer = store.post(&till, &settle, None, &cash(165_000)).await;
    assert_eq!(answer.0, StatusCode::BAD_REQUEST);
    assert_eq!(reason(&answer), "IDEMPOTENCY_KEY_REQUIRED");
    let line = format!("/api/tables/{}/lines", table(1));
    let answer = store.post(&till, &line, None, &json!({})).await;
    assert_eq!(reason(&answer), "IDEMPOTENCY_KEY_REQUIRED");
    assert_eq!(store.events().await, written);
}
