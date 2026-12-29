// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The durable KDS bump (#44, P6 residual).
//!
//! A bump used to be UI-local: each kitchen screen kept its own "done" set, so a second screen never
//! agreed. This proves the fix — `Edge::bump_ticket` writes the durable `kitchen.ticket.bumped`
//! event, marks the projection, and fans it out — so a KDS coming online after the bump reads the
//! same prepared set (`bumped_line_ids`) rather than a private, divergent flag.

use std::sync::Arc;

use pos_core::decision::Actor;
use pos_edge::{Edge, EdgeSession, InMemoryReceipts, LineDraft, StoreIdentity};
use pos_fakes::FakeStore;
use pos_proto::ids::{DeviceId, EmployeeId, MenuItemId, StationId, StoreId, TableId};
use pos_proto::money::{Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{CurrencyCode, OrderLineState};

fn device() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(1)),
        device_id: DeviceId::new(Ulid::from_u128(1)),
    }
}

fn a_pizza(item: u128) -> LineDraft {
    LineDraft {
        menu_item_id: MenuItemId::new(Ulid::from_u128(item)),
        display_name: DisplayName::new("Margherita"),
        quantity: Quantity::ONE,
        unit_price: Money::new(CurrencyCode::VND, 150_000),
        line_total: Money::new(CurrencyCode::VND, 150_000),
        tax_class_id: EdgeSession::standard_tax_class(),
        tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
        seat: None,
        course_id: None,
        modifier_menu_item_ids: Vec::new(),
        note_present: false,
    }
}

#[test]
fn a_bump_is_durable_fanned_out_and_read_back_by_a_late_kds() {
    pos_fakes::executor::run_ready(async {
        let edge = Arc::new(
            Edge::new(
                FakeStore::default(),
                StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
                EdgeSession::bootstrap(),
                Arc::new(InMemoryReceipts::new()),
            )
            .expect("seed"),
        );
        let mut kitchen_feed = edge.fanout().subscribe();

        let table = TableId::new(Ulid::from_u128(900));
        let station = StationId::new(Ulid::from_u128(9));

        // Seat, add two lines, fire them to the kitchen.
        edge.seat_table(device(), table, None).await.expect("seats");
        let line_a = edge
            .add_line(device(), table, a_pizza(500))
            .await
            .expect("adds a line");
        let line_b = edge
            .add_line(device(), table, a_pizza(501))
            .await
            .expect("adds a second line");
        edge.fire_line(device(), line_a.order_line_id, Some(station))
            .await
            .expect("fires line a");
        edge.fire_line(device(), line_b.order_line_id, Some(station))
            .await
            .expect("fires line b");

        // Nothing is bumped yet.
        assert!(
            edge.bumped_line_ids().is_empty(),
            "no line is prepared before a bump"
        );

        // The station bumps the first line — one line of the ticket is made, the other still cooking.
        let view = edge
            .bump_ticket(
                device(),
                line_a.order_id,
                station,
                vec![line_a.order_line_id],
            )
            .await
            .expect("bumps the ticket");
        assert_eq!(view.order_id, line_a.order_id);
        assert_eq!(view.station_id, station);
        assert_eq!(view.order_line_ids, vec![line_a.order_line_id]);

        // The projection now reflects the bump — the prepared set a late-joining KDS reads on connect.
        assert_eq!(
            edge.bumped_line_ids(),
            vec![line_a.order_line_id],
            "the bumped line is in the prepared set; the unbumped line is not"
        );

        // A bump is orthogonal to the line's order state: a made line is still `Fired`.
        assert_eq!(
            edge.line_state(line_a.order_line_id),
            Some(OrderLineState::Fired),
            "a bump does not change the line's order state"
        );

        // The bump reached the fan-out, so every connected KDS folds the same truth.
        let mut seen = Vec::new();
        while let Ok(frame) = kitchen_feed.try_recv() {
            seen.push(frame);
        }
        assert!(
            seen.join("\n").contains("kitchen.ticket.bumped"),
            "the bump was fanned out to the kitchen displays"
        );
    });
}

/// The pass sends a table's food away with one tap and one station, the store's default. Each line
/// is still recorded under the station it was fired to.
#[test]
fn a_bump_of_a_whole_table_names_each_lines_own_station() {
    pos_fakes::executor::run_ready(async {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed");
        let [grill, bar, default_station] =
            [9_u128, 10, 11].map(|id| StationId::new(Ulid::from_u128(id)));
        let table = TableId::new(Ulid::from_u128(900));
        edge.seat_table(device(), table, None).await.expect("seats");
        let mut lines = Vec::new();
        for (item, station) in [(500, grill), (501, bar), (502, grill)] {
            let line = edge
                .add_line(device(), table, a_pizza(item))
                .await
                .expect("adds a line");
            edge.fire_line(device(), line.order_line_id, Some(station))
                .await
                .expect("fires it");
            lines.push(line);
        }
        let [first, drink, second] = lines.as_slice() else {
            unreachable!("three lines were added");
        };
        let mut boards = edge.fanout().subscribe();

        edge.bump_ticket(
            device(),
            first.order_id,
            default_station,
            lines.iter().map(|line| line.order_line_id).collect(),
        )
        .await
        .expect("sends the table away");

        let mut heard = Vec::new();
        while let Ok(frame) = boards.try_recv() {
            let frame: serde_json::Value = serde_json::from_str(&frame).expect("a frame is JSON");
            assert_eq!(frame["event_type"], "kitchen.ticket.bumped");
            heard.push((
                frame["payload"]["station_id"].clone(),
                frame["payload"]["order_line_ids"].clone(),
            ));
        }
        assert_eq!(
            heard,
            vec![
                (
                    serde_json::json!(grill),
                    serde_json::json!([first.order_line_id, second.order_line_id]),
                ),
                (
                    serde_json::json!(bar),
                    serde_json::json!([drink.order_line_id]),
                ),
            ]
        );
        assert_eq!(edge.bumped_line_ids().len(), 3, "the whole table is made");
    });
}

/// A second board's bump of a ticket already bumped changes nothing: it is answered as done, writes
/// no event, and the ticket keeps the time of its first bump, which every read and frame names
/// (ADR-0364 decision 5).
#[test]
fn a_line_bumped_again_keeps_its_first_time_and_records_nothing() {
    pos_fakes::executor::run_ready(async {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed");
        let station = StationId::new(Ulid::from_u128(9));
        let table = TableId::new(Ulid::from_u128(900));
        edge.seat_table(device(), table, None).await.expect("seats");
        let line = edge
            .add_line(device(), table, a_pizza(500))
            .await
            .expect("adds a line");
        edge.fire_line(device(), line.order_line_id, Some(station))
            .await
            .expect("fires it");
        let bumped_time = || {
            edge.kitchen_orders()
                .into_iter()
                .flat_map(|order| order.lines)
                .find(|read| read.order_line_id == line.order_line_id)
                .and_then(|read| read.bumped_time)
        };
        assert_eq!(bumped_time(), None);
        let mut boards = edge.fanout().subscribe();

        let lines = vec![line.order_line_id];
        edge.bump_ticket(device(), line.order_id, station, lines.clone())
            .await
            .expect("bumps it");
        let first = bumped_time().expect("the read says when");
        let frame: serde_json::Value =
            serde_json::from_str(&boards.try_recv().expect("the boards hear it")).expect("JSON");
        assert_eq!(frame["payload"]["bumped_time"], serde_json::json!(first));

        std::thread::sleep(std::time::Duration::from_millis(5));
        let again = edge
            .bump_ticket(device(), line.order_id, station, lines.clone())
            .await
            .expect("is answered as done");
        assert_eq!(again.order_line_ids, lines);
        assert_eq!(bumped_time(), Some(first), "the first bump stands");
        assert!(boards.try_recv().is_err(), "nothing was recorded");
    });
}

/// Two boards and one mistake (ADR-0364 decision 5): the first recall brings the ticket back, the
/// second is answered as done, and after the ticket is bumped again a tap on the first bump's stale
/// entry leaves the second bump alone. A table whose order has left the boards comes back no more.
#[test]
fn a_recall_undoes_the_bump_it_names_and_no_other() {
    pos_fakes::executor::run_ready(async {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed");
        let (grill, bar) = (
            StationId::new(Ulid::from_u128(9)),
            StationId::new(Ulid::from_u128(10)),
        );
        let table = TableId::new(Ulid::from_u128(900));
        edge.seat_table(device(), table, None).await.expect("seats");
        let mut lines = Vec::new();
        let mut order_id = None;
        for (item, station) in [(500, grill), (501, bar)] {
            let line = edge
                .add_line(device(), table, a_pizza(item))
                .await
                .expect("adds a line");
            edge.fire_line(device(), line.order_line_id, Some(station))
                .await
                .expect("fires it");
            order_id = Some(line.order_id);
            lines.push(line.order_line_id);
        }
        let order_id = order_id.expect("two lines were added");
        let bumped_time = || {
            edge.kitchen_orders()
                .into_iter()
                .flat_map(|order| order.lines)
                .find_map(|line| line.bumped_time)
        };
        let bump = || edge.bump_ticket(device(), order_id, grill, lines.clone());
        let recall = |at| edge.recall_ticket(device(), order_id, grill, lines.clone(), at);

        bump().await.expect("all away, by mistake");
        let first = bumped_time().expect("bumped");
        let mut boards = edge.fanout().subscribe();
        recall(first).await.expect("one board brings it back");
        assert!(edge.bumped_line_ids().is_empty());
        let mut stations = Vec::new();
        while let Ok(frame) = boards.try_recv() {
            let frame: serde_json::Value = serde_json::from_str(&frame).expect("a frame is JSON");
            assert_eq!(frame["event_type"], "kitchen.ticket.recalled");
            assert!(frame["payload"].get("notes").is_none(), "no note to bring");
            stations.push(frame["payload"]["station_id"].clone());
        }
        assert_eq!(
            stations,
            vec![serde_json::json!(grill), serde_json::json!(bar)]
        );
        recall(first).await.expect("the other is told it is done");
        assert!(boards.try_recv().is_err(), "and nothing more is recorded");

        std::thread::sleep(std::time::Duration::from_millis(5));
        bump().await.expect("made, and sent away again");
        let second = bumped_time().expect("bumped again");
        assert_ne!(first, second);
        recall(first).await.expect("a stale entry is answered as done");
        assert_eq!(bumped_time(), Some(second), "and leaves the later bump");
    });
}
