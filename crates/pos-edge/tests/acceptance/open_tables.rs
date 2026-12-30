// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a till reads of the tables that are open, and moving or splitting them.

use axum::http::StatusCode;
use pos_proto::ClockSource;
use pos_proto::ids::{MenuItemId, TableId};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{
    ITEM, Store, UNIT_PRICE, WITH_TAX, a_fired_and_prepared_order, a_line_body, a_store,
    a_store_where, post, read, send, vnd,
};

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
/// ([ADR-0128](../../../../docs/adr/0128-a-bill-splits-and-merges.md)).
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
