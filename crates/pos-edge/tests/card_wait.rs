// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A guest at the card terminal is waited for as long as the store says
//! (`billing.card_answer_wait_seconds`,
//! [ADR-0353](../../../docs/adr/0353-a-card-attempt-is-recorded-before-the-terminal-is-asked-and-holds-its-bill.md)
//! decision 4), under the deadline the store ships. That deadline was 60 seconds for every request, and
//! answered `408` to a card the store was still told to wait for.
//!
//! The clock is paused, so the minutes pass at once and the shipped figures are the ones under test.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use pos_core::permission::PermissionSet;
use pos_edge::pairing::Minter;
use pos_edge::{
    Edge, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, Pairing, Sessions, StaffAuth,
    StaffRoster, StoreIdentity, SystemClock,
};
use pos_fakes::{FakePaymentTerminal, FakeStore, fresh_request_key};
use pos_ports::error::PortError;
use pos_ports::payment::{PaymentAttempt, PaymentReference, PaymentRequest, PaymentTerminal};
use pos_proto::ClockSource as _;
use pos_proto::SalesChannel;
use pos_proto::ids::{EmployeeId, MenuItemId, PaymentId, StoreId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use tower::ServiceExt as _;

/// A terminal whose guest takes `takes` to pay.
struct SlowGuest {
    inner: FakePaymentTerminal,
    takes: Duration,
}

impl PaymentTerminal for SlowGuest {
    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentAttempt, PortError> {
        tokio::time::sleep(self.takes).await;
        self.inner.authorize(request).await
    }

    async fn look_up(
        &self,
        payment_id: PaymentId,
        reference: Option<&PaymentReference>,
    ) -> Result<PaymentAttempt, PortError> {
        self.inner.look_up(payment_id, reference).await
    }

    async fn void(
        &self,
        payment_id: PaymentId,
        reference: Option<&PaymentReference>,
    ) -> Result<PaymentAttempt, PortError> {
        self.inner.void(payment_id, reference).await
    }
}

fn vnd(minor: i64) -> Value {
    json!({ "currency_code": "VND", "amount_minor": minor })
}

fn cashier() -> StaffAuth {
    use argon2::password_hash::PasswordHasher as _;
    StaffAuth {
        employee_id: Some(EmployeeId::new(Ulid::from_u128(11))),
        permissions: PermissionSet::default(),
        permissions_with_approval: PermissionSet::EMPTY,
        discount_ceiling: None,
        pin_phc: Some(
            argon2::Argon2::default()
                .hash_password_with_salt(b"2468", b"a-fixed-test-slt")
                .expect("hash")
                .to_string(),
        ),
    }
}

async fn send(
    app: &Router,
    method: &str,
    token: &str,
    path: &str,
    body: &Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("idempotency-key", fresh_request_key())
        .body(Body::from(body.to_string()))
        .expect("a request");
    let response = app.clone().oneshot(request).await.expect("answers");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("a body")
        .to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Takes a card at a store that gives its terminal `wait` seconds, from a guest who takes `takes`, under
/// the deadline the store ships. What the till is answered, and after how long.
async fn a_card(wait: i64, takes: u64) -> (StatusCode, Value, Duration) {
    let class = EdgeSession::standard_tax_class();
    let mut roster = StaffRoster::new();
    roster.insert("C01", cashier());
    let mut session = EdgeSession::bootstrap()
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
    session.billing.card_answer_wait_seconds = Some(wait);
    let edge = Arc::new(
        Edge::new(
            FakeStore::new(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(3))),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seeds")
        .with_card_terminal(SlowGuest {
            inner: FakePaymentTerminal::new(),
            takes: Duration::from_secs(takes),
        }),
    );
    let pairing = Arc::new(Pairing::new());
    let app = pos_edge::http::domain_router(
        Arc::clone(&edge),
        InMemoryQueueNumbers::new(),
        Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new()),
        pos_edge::print_queue::InMemoryPrintQueue::new(),
        pos_edge::print_wake::SharedPrintWake::new(),
        Arc::clone(&pairing),
        Arc::new(Sessions::new()),
        &Arc::new(pos_edge::origins::Origins::new()),
    );
    let app = pos_edge::http::finish_writes(app);
    let app = pos_edge::http::time_out(app, pos_edge::http::card_wait_of(&edge));

    let now = SystemClock.now();
    let (code, _) = pairing.mint(now, Minter::Boot).expect("a code");
    let paired = pairing.redeem(&code, now).await.expect("redeems");
    let till = paired.token().expect("a device").as_str().to_owned();
    let who = json!({ "code": "C01", "pin": "2468" });
    let signed_in = send(&app, "POST", &till, "/api/session/sign-in", &who).await;
    assert_eq!(signed_in.0, StatusCode::OK);
    let (_, read) = send(&app, "GET", &till, "/api/session", &Value::Null).await;
    assert_eq!(read["card_answer_wait_seconds"], wait, "the till is told");

    let table = Ulid::from_u128(701);
    let line = json!({
        "menu_item_id": Ulid::from_u128(500).to_string(), "display_name": "Fake dish",
        "quantity": { "milli": 1_000 }, "unit_price": vnd(150_000), "line_total": vnd(150_000),
        "tax_class_id": class, "tax_rate": { "numerator": 1_000, "denominator": 10_000 },
    });
    let mut bill = Value::Null;
    for (path, body) in [("seat", json!({})), ("lines", line), ("bill", json!({}))] {
        let path = format!("/api/tables/{table}/{path}");
        let (status, answer) = send(&app, "POST", &till, &path, &body).await;
        assert!(status.is_success(), "{path}: {status}");
        bill = answer;
    }
    let path = format!(
        "/api/bills/{}/card",
        bill["bill_id"].as_str().expect("a bill")
    );
    let asked = tokio::time::Instant::now();
    let (status, answer) = send(
        &app,
        "POST",
        &till,
        &path,
        &json!({ "amount": vnd(165_000) }),
    )
    .await;
    (status, answer, asked.elapsed())
}

#[tokio::test(start_paused = true)]
async fn a_guest_who_pays_within_the_stores_wait_is_answered_however_long_that_is() {
    for (wait, takes) in [(120, 70), (300, 290)] {
        let (status, answer, _) = a_card(wait, takes).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{takes} s of the {wait} the store gives"
        );
        assert_eq!(answer["outcome"], "PAYMENT_OUTCOME_CAPTURED");
    }
}

#[tokio::test(start_paused = true)]
async fn a_guest_who_does_not_is_the_stores_own_answer_and_not_a_cut_request() {
    for wait in [30, 120, 300] {
        let (status, answer, after) = a_card(wait, 3_600).await;
        assert_eq!(status, StatusCode::OK, "a wait of {wait} s");
        assert_eq!(answer["outcome"], "PAYMENT_OUTCOME_UNKNOWN");
        let wait = Duration::from_secs(u64::try_from(wait).expect("positive"));
        assert!(
            after >= wait && after < wait + pos_edge::http::CARD_GRACE,
            "{after:?}"
        );
    }
}

/// Every other request keeps the one deadline, resolving a parked card included, and so does a card the
/// terminal's own wait does not end.
#[tokio::test(start_paused = true)]
async fn only_taking_a_card_has_a_limit_of_its_own() {
    let stuck = Router::new().fallback(std::future::pending::<StatusCode>);
    let app = pos_edge::http::time_out(stuck, || Duration::from_secs(300));
    for (method, path, limit) in [
        ("POST", "/api/bills/b/card", 310),
        ("GET", "/api/bills/b/card", 60),
        ("POST", "/api/bills/b/card/p/resolve", 60),
        ("POST", "/api/bills/b/settle", 60),
        ("POST", "/api/activate", 60),
        ("GET", "/api/sync", 60),
    ] {
        let asked = tokio::time::Instant::now();
        let (status, _) = send(&app, method, "none", path, &Value::Null).await;
        assert_eq!(status, StatusCode::REQUEST_TIMEOUT, "{method} {path}");
        assert_eq!(asked.elapsed().as_secs(), limit, "{method} {path}");
    }
}
