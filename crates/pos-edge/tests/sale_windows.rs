// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! An item outside every window its menu sells it in is refused as an 86'd item is
//! ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 3), on the counter's path and the table's alike, and an item with no windows sells as
//! before.
//!
//! The edge reads the minute through its clock, which a test cannot move, so the refused item's
//! window names no weekday: it never opens, whatever the time. The arithmetic of windows against a
//! given weekday and minute is `pos_core::menu::sold_at`'s, tested there.

use std::sync::Arc;

use pos_core::decision::Actor;
use pos_edge::{
    AppError, Edge, EdgeSession, InMemoryReceipts, LineDraft, OrderLineChoice, StoreIdentity,
};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_proto::SalesChannel;
use pos_proto::campaign::PublishedSchedule;
use pos_proto::ids::{DeviceId, EmployeeId, MenuItemId, StoreId, TableId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

fn actor() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn closed() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(700))
}

fn open() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(701))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

/// A store with a fake breakfast item whose window never opens, and a fake item with none.
fn edge() -> Edge<FakeStore> {
    let class = EdgeSession::standard_tax_class();
    let mut breakfast = MenuEntry::new(
        closed(),
        DisplayName::new("Demo breakfast"),
        vnd(50_000),
        class,
    );
    breakfast.availability = vec![PublishedSchedule {
        days: 0,
        start_minute: 0,
        end_minute: 1_439,
    }];
    let always = MenuEntry::new(open(), DisplayName::new("Demo tea"), vnd(20_000), class);
    let rates = TaxRateTable::new()
        .with(class, SalesChannel::DineIn, TaxRate::from_percent(10))
        .with(class, SalesChannel::Takeaway, TaxRate::from_percent(10));
    let session = EdgeSession::bootstrap()
        .with_menu(MenuCatalog::new().with(breakfast).with(always))
        .with_tax_rates(rates);
    Edge::new(
        FakeStore::default(),
        StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

fn choice(menu_item_id: MenuItemId) -> OrderLineChoice {
    OrderLineChoice {
        menu_item_id,
        quantity: Quantity::ONE,
        modifier_menu_item_ids: Vec::new(),
        seat: None,
        course_id: None,
        note_present: false,
        typed_unit_price: None,
        weight_source: None,
    }
}

#[test]
fn the_counter_refuses_an_item_outside_its_windows_and_sells_one_with_none() {
    run_ready(async {
        let edge = edge();
        let order = edge
            .open_counter_order(actor(), SalesChannel::Takeaway)
            .await
            .expect("opens")
            .order_id;
        let refused = edge
            .add_line_to_order(actor(), order, choice(closed()))
            .await;
        assert!(
            matches!(refused, Err(AppError::ItemNotSellable)),
            "{refused:?}"
        );
        assert_eq!(edge.first_sold_out(closed(), &[]), Some(closed()));
        edge.add_line_to_order(actor(), order, choice(open()))
            .await
            .expect("an item with no windows sells");
        assert_eq!(edge.first_sold_out(open(), &[]), None);
        // A modifier outside its windows refuses the line it is on, as a sold-out one does.
        assert_eq!(edge.first_sold_out(open(), &[closed()]), Some(closed()));
    });
}

#[test]
fn the_table_path_refuses_an_item_outside_its_windows() {
    run_ready(async {
        let edge = edge();
        let table = TableId::new(Ulid::from_u128(42));
        edge.seat_table(actor(), table, None).await.expect("seats");
        let draft = LineDraft {
            menu_item_id: closed(),
            display_name: DisplayName::new("Demo breakfast"),
            quantity: Quantity::ONE,
            unit_price: vnd(50_000),
            line_total: vnd(50_000),
            tax_class_id: EdgeSession::standard_tax_class(),
            tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
            seat: None,
            course_id: None,
            modifier_menu_item_ids: Vec::new(),
            note_present: false,
        };
        let refused = edge.add_line(actor(), table, draft).await;
        assert!(
            matches!(refused, Err(AppError::ItemNotSellable)),
            "{refused:?}"
        );
    });
}
