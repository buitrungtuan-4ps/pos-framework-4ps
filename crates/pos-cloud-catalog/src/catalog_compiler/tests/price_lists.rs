// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A delivery app's own price list, derived from the same base (ADR-0300).

use pos_proto::enums::SalesChannel;
use pos_proto::menu::{MAX_PRICE_LISTS, PriceAdjustMode, PriceListCode};

use super::price_rules::rule;
use super::{item, item_id, menu, menu_id, placement, price, vnd};
use crate::catalog::MenuPriceRule;
use crate::catalog_compiler::{CompileError, compile_menu_with_rules};

fn code(text: &str) -> PriceListCode {
    PriceListCode::parse(text).expect("a code")
}

/// A rule for `list` under delivery: dine-in plus `bps`, rounded to 1,000.
fn list_rule(on_menu: u128, list: &str, bps: i32) -> MenuPriceRule {
    MenuPriceRule {
        price_list_code: Some(code(list)),
        ..rule(
            on_menu,
            SalesChannel::Delivery,
            PriceAdjustMode::PlusPercent,
            None,
            Some(bps),
            1_000,
        )
    }
}

fn delivery_rule(on_menu: u128) -> MenuPriceRule {
    rule(
        on_menu,
        SalesChannel::Delivery,
        PriceAdjustMode::PlusPercent,
        None,
        Some(1_800),
        1_000,
    )
}

#[test]
fn each_list_derives_from_the_typed_base_and_an_item_without_one_keeps_the_delivery_price() {
    let items = [
        item(500, "Margherita"),
        item(501, "Marinara"),
        item(502, "Tiramisu"),
    ];
    let menus = [menu(10, None)];
    let placements = vec![
        placement(10, 500, vec![price(SalesChannel::DineIn, 150_000)], true),
        // Delivery typed, no dine-in base: the list has nothing to derive from.
        placement(10, 501, vec![price(SalesChannel::Delivery, 130_000)], true),
        // Dine-in only and no delivery rule would reach it — but there is one, so it sells.
        placement(10, 502, vec![price(SalesChannel::DineIn, 60_000)], true),
    ];
    let rules = [
        delivery_rule(10),
        list_rule(10, "APP_A", 2_000),
        list_rule(10, "APP_B", 1_800),
    ];
    let book =
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &rules, menu_id(10))
            .expect("compile");
    let on = |list: &str, n: u128| {
        book.price_list(SalesChannel::Delivery, &code(list))
            .and_then(|catalog| catalog.get(item_id(n)))
            .map(|entry| entry.unit_price)
    };
    // 150,000 + 20 % = 180,000; + 18 % = 177,000, the delivery price.
    assert_eq!(on("APP_A", 500), Some(vnd(180_000)));
    assert_eq!(on("APP_B", 500), Some(vnd(177_000)));
    assert_eq!(
        on("APP_A", 501),
        Some(vnd(130_000)),
        "no typed base: the delivery price"
    );
    // 60,000 + 20 % = 72,000.
    assert_eq!(on("APP_A", 502), Some(vnd(72_000)));
    assert_eq!(book.price_lists().len(), 2);
    assert_eq!(
        book.catalog_for(SalesChannel::Delivery)
            .get(item_id(500))
            .map(|entry| entry.unit_price),
        Some(vnd(177_000)),
        "the channel's own catalog does not move"
    );
}

#[test]
fn an_item_delivery_does_not_sell_is_not_on_its_list_and_a_store_menus_rule_wins() {
    let items = [item(500, "Margherita"), item(501, "Staff meal")];
    let menus = [menu(10, None), menu(11, Some(10))];
    let placements = vec![
        placement(
            10,
            500,
            vec![
                price(SalesChannel::DineIn, 100_000),
                price(SalesChannel::Delivery, 110_000),
            ],
            true,
        ),
        placement(10, 501, vec![price(SalesChannel::DineIn, 30_000)], true),
    ];
    let rules = [list_rule(10, "APP_A", 1_000), list_rule(11, "APP_A", 3_000)];
    let book =
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &rules, menu_id(11))
            .expect("compile");
    let list = book
        .price_list(SalesChannel::Delivery, &code("APP_A"))
        .expect("the list");
    assert_eq!(
        list.get(item_id(500)).map(|entry| entry.unit_price),
        Some(vnd(130_000)),
        "the store menu's +30 % over its brand's +10 %"
    );
    assert!(
        list.get(item_id(501)).is_none(),
        "not sold for delivery, not sold on the list"
    );
}

#[test]
fn a_menu_with_no_list_compiles_as_before_and_too_many_lists_are_refused() {
    let items = [item(500, "Margherita")];
    let menus = [menu(10, None)];
    let placements = vec![placement(
        10,
        500,
        vec![price(SalesChannel::DineIn, 100_000)],
        true,
    )];
    let plain = [delivery_rule(10)];
    let book =
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &plain, menu_id(10))
            .expect("compile");
    assert!(book.price_lists().is_empty());
    let json = serde_json::to_value(&book).expect("serialise");
    assert!(json.get("price_lists").is_none());

    let many: Vec<MenuPriceRule> = (0..=MAX_PRICE_LISTS)
        .map(|n| list_rule(10, &format!("APP_{n}"), 1_000))
        .collect();
    assert_eq!(
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &many, menu_id(10)),
        Err(CompileError::TooManyPriceLists(MAX_PRICE_LISTS + 1))
    );
}

#[test]
fn a_list_may_start_from_its_own_channels_typed_price() {
    // ADR-0302 decision 3: "APP_A = Delivery + 2 %", from the typed delivery price.
    let items = [item(500, "Margherita"), item(501, "Marinara")];
    let menus = [menu(10, None)];
    let placements = vec![
        placement(
            10,
            500,
            vec![
                price(SalesChannel::DineIn, 150_000),
                price(SalesChannel::Delivery, 175_000),
            ],
            true,
        ),
        placement(10, 501, vec![price(SalesChannel::DineIn, 130_000)], true),
    ];
    let own = MenuPriceRule {
        base_sales_channel: pos_proto::wire_enum::Open::from_known(SalesChannel::Delivery),
        ..list_rule(10, "APP_A", 200)
    };
    let book =
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &[own], menu_id(10))
            .expect("compile");
    let list = book
        .price_list(SalesChannel::Delivery, &code("APP_A"))
        .expect("the list");
    // 175,000 + 2 % = 178,500 → 179,000.
    assert_eq!(
        list.get(item_id(500)).map(|entry| entry.unit_price),
        Some(vnd(179_000))
    );
    assert!(
        list.get(item_id(501)).is_none(),
        "no delivery price: not sold for delivery, not on its list"
    );
}
