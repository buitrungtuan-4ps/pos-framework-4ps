// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A price typed for an item on a price list (ADR-0302 decision 1): the list price, else the list's
//! rule, else the channel's price.

use pos_proto::enums::SalesChannel;
use pos_proto::menu::{PriceAdjustMode, PriceListCode};
use pos_proto::wire_enum::Open;

use super::price_rules::rule;
use super::{item, item_id, menu, menu_id, placement, price, vnd};
use crate::catalog::{ListPrice, MenuPlacement, MenuPriceRule};
use crate::catalog_compiler::compile_menu_with_rules;

fn code(text: &str) -> PriceListCode {
    PriceListCode::parse(text).expect("a code")
}

fn on_list(list: &str, minor: i64) -> ListPrice {
    ListPrice {
        sales_channel: Open::from_known(SalesChannel::Delivery),
        price_list_code: code(list),
        unit_price: vnd(minor),
    }
}

fn listed(mut placement: MenuPlacement, prices: Vec<ListPrice>) -> MenuPlacement {
    placement.list_prices = prices;
    placement
}

/// `APP_A` under delivery: dine-in plus 20 %, rounded to 1,000.
fn app_a_rule() -> MenuPriceRule {
    MenuPriceRule {
        price_list_code: Some(code("APP_A")),
        ..rule(
            10,
            SalesChannel::Delivery,
            PriceAdjustMode::PlusPercent,
            None,
            Some(2_000),
            1_000,
        )
    }
}

#[test]
fn a_list_price_wins_over_the_lists_rule_and_an_item_without_one_follows_the_rule() {
    let items = [item(500, "Margherita"), item(501, "Marinara")];
    let menus = [menu(10, None)];
    let both = vec![
        price(SalesChannel::DineIn, 150_000),
        price(SalesChannel::Delivery, 170_000),
    ];
    let placements = vec![
        listed(
            placement(10, 500, both.clone(), true),
            vec![on_list("APP_A", 185_000)],
        ),
        placement(10, 501, both, true),
    ];
    let book = compile_menu_with_rules(
        &items,
        &menus,
        &placements,
        (&[], &[]),
        &[app_a_rule()],
        menu_id(10),
    )
    .expect("compile");
    let list = book
        .price_list(SalesChannel::Delivery, &code("APP_A"))
        .expect("the list");
    let at = |n: u128| list.get(item_id(n)).map(|entry| entry.unit_price);
    assert_eq!(at(500), Some(vnd(185_000)), "the typed list price");
    assert_eq!(at(501), Some(vnd(180_000)), "150,000 + 20 %");
    assert_eq!(
        book.catalog_for(SalesChannel::Delivery)
            .get(item_id(500))
            .map(|entry| entry.unit_price),
        Some(vnd(170_000)),
        "a list price never reaches the channel's own catalog"
    );
}

#[test]
fn a_list_named_only_by_a_list_price_compiles_and_falls_back_to_the_channel_price() {
    let items = [
        item(500, "Margherita"),
        item(501, "Marinara"),
        item(502, "Staff meal"),
    ];
    let menus = [menu(10, None)];
    let placements = vec![
        listed(
            placement(10, 500, vec![price(SalesChannel::Delivery, 170_000)], true),
            vec![on_list("APP_B", 165_000)],
        ),
        placement(10, 501, vec![price(SalesChannel::Delivery, 140_000)], true),
        // A list price on an item delivery does not sell: it is not sold on the list either.
        listed(
            placement(10, 502, vec![price(SalesChannel::DineIn, 30_000)], true),
            vec![on_list("APP_B", 25_000)],
        ),
    ];
    let book = compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &[], menu_id(10))
        .expect("compile");
    let list = book
        .price_list(SalesChannel::Delivery, &code("APP_B"))
        .expect("a list price names the list");
    let at = |n: u128| list.get(item_id(n)).map(|entry| entry.unit_price);
    assert_eq!(at(500), Some(vnd(165_000)));
    assert_eq!(at(501), Some(vnd(140_000)), "no list price: the base price");
    assert_eq!(at(502), None, "not sold for delivery, not sold on the list");
    assert_eq!(book.price_lists().len(), 1);
}

#[test]
fn a_child_menus_placement_replaces_its_parents_list_prices() {
    let items = [item(500, "Margherita")];
    let menus = [menu(10, None), menu(11, Some(10))];
    let delivery = vec![price(SalesChannel::Delivery, 170_000)];
    let placements = vec![
        listed(
            placement(10, 500, delivery.clone(), true),
            vec![on_list("APP_A", 185_000)],
        ),
        placement(11, 500, delivery, true),
    ];
    let book = compile_menu_with_rules(
        &items,
        &menus,
        &placements,
        (&[], &[]),
        &[app_a_rule()],
        menu_id(11),
    )
    .expect("compile");
    assert_eq!(
        book.price_list(SalesChannel::Delivery, &code("APP_A"))
            .and_then(|list| list.get(item_id(500)))
            .map(|entry| entry.unit_price),
        Some(vnd(170_000)),
        "the store's placement types no list price and no dine-in base: the delivery price"
    );
}
