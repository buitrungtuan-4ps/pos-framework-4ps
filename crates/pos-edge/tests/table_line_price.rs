// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge prices a table's line from its own menu and tax table, whatever the device sent
//! ([ADR-0290](../../../docs/adr/0290-the-edge-prices-a-tables-line-as-it-prices-every-other.md)). A
//! lower price is a price override, with its reason and approver (ADR-0219), not a field on the add.

use std::sync::Arc;

use pos_core::decision::Actor;
use pos_edge::{AppError, Edge, EdgeSession, InMemoryReceipts, LineDraft, StoreIdentity};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_proto::SalesChannel;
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

fn pizza() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(700))
}

fn cheese() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(701))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

/// A store selling a fake pizza at 150,000 with a 20,000 topping, taxed at 8% to eat in.
fn edge() -> Edge<FakeStore> {
    let class = EdgeSession::standard_tax_class();
    let menu = MenuCatalog::new()
        .with(MenuEntry::new(
            pizza(),
            DisplayName::new("Demo pizza"),
            vnd(150_000),
            class,
        ))
        .with(MenuEntry::new(
            cheese(),
            DisplayName::new("Demo cheese"),
            vnd(20_000),
            class,
        ));
    let rates = TaxRateTable::new().with(class, SalesChannel::DineIn, TaxRate::from_percent(8));
    let session = EdgeSession::bootstrap()
        .with_menu(menu)
        .with_tax_rates(rates);
    Edge::new(
        FakeStore::default(),
        StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

/// A line as a device could send it: any price, any rate, any name.
fn draft(item: MenuItemId, modifiers: Vec<MenuItemId>, unit: i64, rate_bps: i64) -> LineDraft {
    LineDraft {
        menu_item_id: item,
        display_name: DisplayName::new("Whatever the device said"),
        quantity: Quantity::from_milli(2_000),
        unit_price: vnd(unit),
        line_total: vnd(unit * 2),
        tax_class_id: EdgeSession::standard_tax_class(),
        tax_rate: Ratio::basis_points(rate_bps).expect("a valid rate"),
        seat: None,
        course_id: None,
        modifier_menu_item_ids: modifiers,
        note_present: false,
    }
}

#[test]
fn a_table_line_is_priced_from_the_menu_not_from_the_device() {
    run_ready(async {
        let edge = edge();
        let table = TableId::new(Ulid::from_u128(42));
        edge.seat_table(actor(), table, None).await.expect("seats");
        // One đồng at no tax, as the Phase 10 demo recorded it.
        edge.add_line(actor(), table, draft(pizza(), vec![cheese()], 1, 0))
            .await
            .expect("the line is added");
        let order = edge
            .order_for_table(table)
            .expect("the table holds an order");
        let totals = edge.order_totals(order).expect("totals");
        // Two pizzas with cheese at the menu's 170,000, taxed at the store's 8%, not the device's 0%.
        assert_eq!(totals.subtotal, vnd(340_000));
        assert_eq!(totals.tax_total, vnd(27_200));
        let line = edge.live_orders().into_iter().find(|o| o.order_id == order);
        let line = line.expect("the order is live").lines.into_iter().next();
        assert_eq!(
            line.expect("one line").display_name,
            DisplayName::new("Demo pizza")
        );
    });
}

#[test]
fn a_table_line_the_menu_cannot_price_is_refused_rather_than_recorded() {
    run_ready(async {
        let edge = edge();
        let table = TableId::new(Ulid::from_u128(43));
        edge.seat_table(actor(), table, None).await.expect("seats");
        let unknown = MenuItemId::new(Ulid::from_u128(999));
        let refused = edge
            .add_line(actor(), table, draft(unknown, Vec::new(), 50_000, 800))
            .await;
        assert!(
            matches!(refused, Err(AppError::ItemNotSellable)),
            "{refused:?}"
        );
    });
}

#[test]
fn a_store_that_has_synced_no_menu_records_the_line_as_sent() {
    // ADR-0290 decision 6: nothing to price from, and the till shows nothing to sell either.
    run_ready(async {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        let table = TableId::new(Ulid::from_u128(44));
        edge.seat_table(actor(), table, None).await.expect("seats");
        edge.add_line(actor(), table, draft(pizza(), Vec::new(), 50_000, 1_000))
            .await
            .expect("the line is added");
        let order = edge
            .order_for_table(table)
            .expect("the table holds an order");
        assert_eq!(
            edge.order_totals(order).expect("totals").subtotal,
            vnd(100_000)
        );
    });
}
