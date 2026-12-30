// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Relayed takeaway orders and walk-ins, sold at the counter.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_edge::{EdgeOrderIn, EdgeSession};
use pos_ports::order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderIn};
use pos_proto::ids::{MenuItemId, TableId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::quantity::Quantity;
use pos_proto::ulid::Ulid;
use pos_proto::{ClockSource, Open, SalesChannel};
use serde_json::{Value, json};

use super::{
    ITEM, Store, UNIT_PRICE, WITH_TAX, a_store, a_store_where, post, read, send, store_id, vnd,
};

/// Takeaway: an order relayed from the cloud is accepted, priced by the store, given a queue number,
/// and idempotent under retry.
///
/// Takeaway does not arrive by an inbound edge route — the store pulls it
/// ([ADR-0058](../../../../docs/adr/0058-cloud-store-relay.md)) — so intake runs through the port, as it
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
/// fixture. That decision is [ADR-0093](../../../../docs/adr/0093-bill-keyed-on-order.md) and it has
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
/// calls ([ADR-0093](../../../../docs/adr/0093-bill-keyed-on-order.md)).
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
