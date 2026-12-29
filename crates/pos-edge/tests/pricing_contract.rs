// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge's half of the pricing contract
//! ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4, `pos_contract_tests::pricing`): on the book the cloud compiles from the shared
//! table (`fixtures/pricing/book.json`, checked by the cloud's half) and the table's tax rates,
//! every case sent to a table's line route and to a counter order's line route is priced, or
//! refused, as the table says. The priced line is read from `sales.order_line.added`, the record.
//!
//! A table's line carries the device's copy of the amounts; they are sent as 1₫ here, so a case
//! passes only if the edge prices the line itself (ADR-0290).
//!
//! A case that names a price list is a vendor's order
//! ([ADR-0300](../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
//! decision 4): it is sent through the store's order intake from a vendor whose entry in the
//! `vendors` node names that list, priced at the store's menu, and read from the same event; then
//! the till adds the same line to that order, which is priced from the same list. Each line records
//! the list that priced it
//! ([ADR-0302](../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
//! decision 4).

use std::num::NonZeroU32;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use pos_contract_tests::pricing::{self, Case, Outcome, PricingFixture, Side, bps_of};
use pos_edge::pairing::Minter;
use pos_edge::{
    Edge, EdgeOrderIn, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, OrderLineChoice,
    Pairing, Sessions, StaffAuth, StaffRoster, StoreIdentity, SystemClock,
};
use pos_fakes::FakeStore;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_ports::order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderIn};
use pos_proto::ClockSource;
use pos_proto::ids::{DeviceId, EmployeeId, OrderId, StoreId, TableId, VendorId};
use pos_proto::menu::PriceListCode;
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::vendors::{PublishedVendor, PublishedVendors, VendorPriceSource};
use serde_json::{Value, json};
use tower::ServiceExt;

const SALT: &[u8] = b"a-fixed-test-slt";
const STAFF_CODE: &str = "C01";
const STAFF_PIN: &str = "2468";

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(1))
}

fn hash_of(pin: &str) -> String {
    use argon2::Argon2;
    use argon2::password_hash::PasswordHasher as _;
    Argon2::default()
        .hash_password_with_salt(pin.as_bytes(), SALT)
        .expect("hash")
        .to_string()
}

/// The domain router over the shared book and the table's rates, with a device paired and signed
/// in, and the store it records to.
async fn app(table: &PricingFixture) -> (Router, String, FakeStore) {
    let mut staff = StaffRoster::new();
    staff.insert(
        STAFF_CODE,
        StaffAuth {
            employee_id: Some(EmployeeId::new(Ulid::from_u128(11))),
            permissions: pos_core::permission::PermissionSet::default(),
            permissions_with_approval: pos_core::permission::PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(hash_of(STAFF_PIN)),
        },
    );
    let store = FakeStore::default();
    let session = EdgeSession::bootstrap()
        .with_staff(staff)
        .with_menu_book(pricing::book())
        .with_tax_rates(table.tax_rate_table());
    let edge = Arc::new(
        Edge::new(
            store.clone(),
            StoreIdentity::for_store(store_id()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed"),
    );
    let pairing = Arc::new(Pairing::new());
    let now = SystemClock.now();
    let (code, _) = pairing.mint(now, Minter::Boot).expect("mint a code");
    let token = pairing
        .redeem(&code, now)
        .await
        .expect("redeem")
        .token()
        .expect("a fresh code pairs a device")
        .as_str()
        .to_owned();
    let router = pos_edge::http::domain_router(
        edge,
        InMemoryQueueNumbers::new(),
        Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new()),
        pos_edge::print_queue::InMemoryPrintQueue::new(),
        pos_edge::print_wake::SharedPrintWake::new(),
        pairing,
        Arc::new(Sessions::new()),
        &Arc::new(pos_edge::origins::Origins::new()),
    );
    let (status, _, _) = send(
        &router,
        &token,
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the seeded staff signs in");
    (router, token, store)
}

/// A POST: its status, JSON body, and `pos-error-reason`.
async fn send(
    router: &Router,
    token: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value, Option<String>) {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("idempotency-key", pos_fakes::fresh_request_key())
        .header("authorization", format!("Bearer {token}"))
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .expect("request builds");
    let response = router.clone().oneshot(request).await.expect("responds");
    let status = response.status();
    let reason = response
        .headers()
        .get("pos-error-reason")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        reason,
    )
}

/// The newest `sales.order_line.added` in the log, as an outcome.
async fn last_priced(store: &FakeStore) -> Outcome {
    let query = EventQuery::first(store_id(), NonZeroU32::new(4_096).expect("non-zero"));
    let logged = store.read(&query).await.expect("read the log");
    let line: Value = logged
        .iter()
        .rev()
        .find(|envelope| envelope.event_type.as_str() == "sales.order_line.added")
        .map(|envelope| serde_json::from_str(envelope.data.as_json()).expect("json"))
        .expect("a line was recorded");
    let minor = |field: &str| line[field]["amount_minor"].as_i64().unwrap_or(i64::MIN);
    Outcome::Priced {
        unit_price: minor("unit_price"),
        line_total: minor("line_total"),
        tax_bps: bps_of(
            line["tax_rate"]["numerator"].as_i64().unwrap_or(0),
            line["tax_rate"]["denominator"].as_i64().unwrap_or(0),
        )
        .unwrap_or(u32::MAX),
    }
}

/// The price list the newest `sales.order_line.added` records it was priced from (ADR-0302).
async fn last_price_list(store: &FakeStore) -> Option<String> {
    let query = EventQuery::first(store_id(), NonZeroU32::new(4_096).expect("non-zero"));
    let logged = store.read(&query).await.expect("read the log");
    logged
        .iter()
        .rev()
        .find(|envelope| envelope.event_type.as_str() == "sales.order_line.added")
        .and_then(|envelope| {
            let line: Value = serde_json::from_str(envelope.data.as_json()).expect("json");
            line["price_list_code"].as_str().map(str::to_owned)
        })
}

/// The newest line, as an outcome, checked to record `carried`, the list that priced it (ADR-0302
/// decision 4), and, for a line the till added, to be priced as `taken`, the order's own line.
async fn check_line(
    store: &FakeStore,
    side: &str,
    name: &str,
    carried: Option<&PriceListCode>,
    taken: Option<&Outcome>,
    wrong: &mut Vec<String>,
) -> Outcome {
    let recorded = last_price_list(store).await;
    if recorded.as_deref() != carried.map(PriceListCode::as_str) {
        wrong.push(format!(
            "{side}, {name}: recorded list {recorded:?}, want {carried:?}"
        ));
    }
    let priced = last_priced(store).await;
    if let Some(taken) = taken.filter(|taken| **taken != priced) {
        wrong.push(format!("{side}, {name}: got {priced:?}, want {taken:?}"));
    }
    priced
}

/// A line the till adds to the vendor's order, the same as `line`, is priced, and records its list,
/// as the order's own line is (ADR-0302 decision 4).
async fn check_till_add(
    edge: &Edge<FakeStore>,
    store: &FakeStore,
    name: &str,
    (order_id, line): (OrderId, &InboundOrderLine),
    carried: Option<&PriceListCode>,
    taken: &Outcome,
    wrong: &mut Vec<String>,
) {
    let actor = pos_core::Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(11)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    };
    let choice = OrderLineChoice {
        menu_item_id: line.menu_item_id,
        quantity: line.quantity,
        modifier_menu_item_ids: line.modifier_menu_item_ids.clone(),
        seat: None,
        course_id: None,
        note_present: false,
        typed_unit_price: None,
        weight_source: None,
    };
    match edge.add_line_to_order(actor, order_id, choice).await {
        Ok(_) => {
            check_line(store, "till add", name, carried, Some(taken), wrong).await;
        }
        Err(error) => wrong.push(format!("till add, {name}: {error}")),
    }
}

/// What a line route answered, as an outcome.
async fn outcome_of(
    store: &FakeStore,
    (status, body, reason): (StatusCode, Value, Option<String>),
) -> Outcome {
    if status == StatusCode::OK {
        return last_priced(store).await;
    }
    Outcome::Refused(reason.unwrap_or_else(|| format!("HTTP {status}: {body}")))
}

/// The case's line as a device sends it: the options as a tree, and, for a table's line, a device
/// copy of the amounts the edge must not trust.
fn line_body(table: &PricingFixture, case: &Case, for_table: bool) -> Value {
    let choices: Vec<Value> = case
        .choices
        .iter()
        .map(|choice| {
            let mut body = json!({
                "menu_item_id": table.item_id(&choice.item), "quantity": choice.quantity,
            });
            if let Some(parent) = choice.parent_index {
                body["parent_index"] = json!(parent);
            }
            body
        })
        .collect();
    let mut body = json!({
        "menu_item_id": table.item_id(&case.item),
        "quantity": Quantity::from_whole(case.quantity).expect("a whole quantity"),
        "modifier_choices": choices,
    });
    if for_table {
        let device_copy = json!({ "currency_code": table.currency_code, "amount_minor": 1 });
        body["display_name"] = json!("device copy");
        body["unit_price"] = device_copy.clone();
        body["line_total"] = device_copy;
        body["tax_class_id"] = json!(pricing::ulid_text(7));
        body["tax_rate"] = json!({ "numerator": 1, "denominator": 10_000 });
        body["note_present"] = json!(false);
    }
    body
}

#[tokio::test]
async fn every_shared_case_is_priced_by_the_edge_s_line_routes_as_the_table_says() {
    let table = pricing::fixture();
    let (router, token, store) = app(&table).await;
    let mut wrong = Vec::new();
    let mut at_tables = 0_usize;
    for (n, case) in (0_u128..).zip(&table.cases) {
        // A price list is picked by a vendor's order (ADR-0300 decision 4), which no line route
        // makes: `every_price_list_case_is_priced_by_the_store_s_order_intake` prices those.
        if case.price_list_code.is_some() {
            continue;
        }
        let expected = case.expected(Side::Edge);

        // A counter order on the case's channel.
        let (status, opened, reason) = send(
            &router,
            &token,
            "/api/orders",
            Some(json!({ "channel": case.sales_channel })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}: open {reason:?}",
            case.name
        );
        let order_id = opened["order_id"].as_str().expect("an order id");
        let answered = send(
            &router,
            &token,
            &format!("/api/orders/{order_id}/lines"),
            Some(line_body(&table, case, false)),
        )
        .await;
        let counter = outcome_of(&store, answered).await;
        if counter != expected {
            wrong.push(format!(
                "counter, {}: got {counter:?}, want {expected:?}",
                case.name
            ));
        }

        // A table is dine-in.
        if case.sales_channel != "SALES_CHANNEL_DINE_IN" {
            continue;
        }
        at_tables += 1;
        let table_id = TableId::new(Ulid::from_u128(1_000 + n));
        let (status, _, reason) = send(
            &router,
            &token,
            &format!("/api/tables/{table_id}/seat"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{}: seat {reason:?}", case.name);
        let answered = send(
            &router,
            &token,
            &format!("/api/tables/{table_id}/lines"),
            Some(line_body(&table, case, true)),
        )
        .await;
        let at_table = outcome_of(&store, answered).await;
        if at_table != expected {
            wrong.push(format!(
                "table, {}: got {at_table:?}, want {expected:?}",
                case.name
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(at_tables > 0, "the dine-in cases reach a table's route");
}

/// A vendor whose entry names `code`, priced at the store's menu so the line is the list's price.
fn vendor_naming(n: u128, code: &str) -> PublishedVendor {
    PublishedVendor {
        vendor_id: VendorId::new(Ulid::from_u128(n)),
        display_name: DisplayName::new("Sandbox delivery"),
        staff_confirm: false,
        prep_minutes: 20,
        kitchen_release: pos_proto::Open::default(),
        price_source: pos_proto::Open::from_known(VendorPriceSource::Menu),
        price_difference_bps: 0,
        payment: pos_proto::Open::default(),
        commission_bps: 0,
        price_list_code: PriceListCode::parse(code),
    }
}

#[tokio::test]
async fn every_price_list_case_is_priced_by_the_store_s_order_intake() {
    let table = pricing::fixture();
    let cases: Vec<&Case> = table
        .cases
        .iter()
        .filter(|case| case.price_list_code.is_some())
        .collect();
    let vendors: Vec<PublishedVendor> = (1_u128..)
        .zip(&cases)
        .map(|(n, case)| vendor_naming(0xBEE0 + n, case.price_list_code.as_deref().unwrap_or("")))
        .collect();
    let mut session = EdgeSession::bootstrap()
        .with_menu_book(pricing::book())
        .with_tax_rates(table.tax_rate_table());
    session.vendors = PublishedVendors::new(vendors.clone());
    let store = FakeStore::default();
    let edge = Arc::new(
        Edge::new(
            store.clone(),
            StoreIdentity::for_store(store_id()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed"),
    );
    let intake = EdgeOrderIn::new(
        Arc::clone(&edge),
        InMemoryQueueNumbers::new(),
        DeviceId::new(Ulid::from_u128(20)),
    );
    let mut wrong = Vec::new();
    for (case, vendor) in cases.iter().zip(&vendors) {
        assert!(
            case.choices
                .iter()
                .all(|choice| choice.parent_index.is_none() && choice.quantity == 1),
            "{}: an intake line names its options flat",
            case.name
        );
        let order = InboundOrder {
            external_reference: ExternalReference::parse(&format!("{}:A1", vendor.vendor_id))
                .expect("a reference"),
            sales_channel: pos_proto::Open::from_known(case.channel()),
            store_id: store_id(),
            table_id: None,
            subject_id: None,
            vendor_id: Some(vendor.vendor_id),
            lines: vec![InboundOrderLine {
                menu_item_id: table.item_id(&case.item),
                quantity: Quantity::from_whole(case.quantity).expect("a whole quantity"),
                modifier_menu_item_ids: case
                    .choices
                    .iter()
                    .map(|choice| table.item_id(&choice.item))
                    .collect(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_contract_tests::fixtures::instant(),
        };
        let taken = match intake.submit(&order).await {
            Ok(accepted) => {
                // The line names the list that priced it, and none when the book lacks the list
                // and the channel's prices did (ADR-0302 decision 4).
                let carried = vendor
                    .price_list_code
                    .as_ref()
                    .filter(|code| pricing::book().price_list(case.channel(), code).is_some());
                let taken =
                    check_line(&store, "intake", &case.name, carried, None, &mut wrong).await;
                let line = &order.lines[0];
                let ordered = (accepted.order_id, line);
                check_till_add(
                    &edge, &store, &case.name, ordered, carried, &taken, &mut wrong,
                )
                .await;
                taken
            }
            Err(error) => Outcome::Refused(format!("{error}")),
        };
        let expected = case.expected(Side::Edge);
        if taken != expected {
            wrong.push(format!(
                "intake, {}: got {taken:?}, want {expected:?}",
                case.name
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(!cases.is_empty(), "the table carries price list cases");
}
