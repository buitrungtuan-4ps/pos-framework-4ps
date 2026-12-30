// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Changing an order before and after the kitchen is told of it.

use axum::http::StatusCode;
use pos_proto::ids::{MenuItemId, StationId, TableId};
use pos_proto::quantity::Quantity;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{ITEM, Store, UNIT_PRICE, a_line_body, a_store, a_store_where, post, read, send};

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
