// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A channel's prices derived from one base (ADR-0292).

use pos_proto::enums::SalesChannel;
use pos_proto::menu::PriceAdjustMode;
use pos_proto::wire_enum::Open;

use super::{item, item_id, menu, menu_id, placement, price, tenant, vnd};
use crate::catalog::MenuPriceRule;
use crate::catalog_compiler::{CompileError, compile_menu_with_rules};

pub(super) fn rule(
    on_menu: u128,
    channel: SalesChannel,
    mode: PriceAdjustMode,
    amount: Option<i64>,
    bps: Option<i32>,
    step: i64,
) -> MenuPriceRule {
    MenuPriceRule {
        tenant_id: tenant(),
        menu_id: menu_id(on_menu),
        sales_channel: Open::from_known(channel),
        price_list_code: None,
        base_sales_channel: Open::from_known(SalesChannel::DineIn),
        adjust_mode: Open::from_known(mode),
        amount,
        bps,
        rounding_step: step,
    }
}

#[test]
fn delivery_follows_dine_in_plus_a_share_and_a_typed_price_overrides_it() {
    let items = [item(500, "Margherita"), item(501, "Marinara")];
    let menus = [menu(10, None)];
    let placements = vec![
        placement(10, 500, vec![price(SalesChannel::DineIn, 159_000)], true),
        placement(
            10,
            501,
            vec![
                price(SalesChannel::DineIn, 140_000),
                price(SalesChannel::Delivery, 150_000),
            ],
            true,
        ),
    ];
    let rules = [
        rule(
            10,
            SalesChannel::Delivery,
            PriceAdjustMode::PlusPercent,
            None,
            Some(1_800),
            1_000,
        ),
        rule(
            10,
            SalesChannel::Takeaway,
            PriceAdjustMode::None,
            None,
            None,
            0,
        ),
    ];
    let book =
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &rules, menu_id(10))
            .expect("compile");
    let delivery = book.catalog_for(SalesChannel::Delivery);
    assert_eq!(
        delivery.get(item_id(500)).map(|entry| entry.unit_price),
        Some(vnd(188_000)),
        "159,000 + 18 % → 188,000"
    );
    assert_eq!(
        delivery.get(item_id(501)).map(|entry| entry.unit_price),
        Some(vnd(150_000)),
        "the typed price wins"
    );
    let takeaway = book.catalog_for(SalesChannel::Takeaway);
    assert_eq!(
        takeaway.get(item_id(500)).map(|entry| entry.unit_price),
        Some(vnd(159_000))
    );
}

#[test]
fn a_store_menus_rule_wins_over_its_brand_menus_and_no_rule_compiles_as_before() {
    let items = [item(500, "Margherita")];
    let menus = [menu(10, None), menu(11, Some(10))];
    let placements = vec![placement(
        10,
        500,
        vec![price(SalesChannel::DineIn, 100_000)],
        true,
    )];
    let rules = [
        rule(
            10,
            SalesChannel::Delivery,
            PriceAdjustMode::PlusAmount,
            Some(10_000),
            None,
            0,
        ),
        rule(
            11,
            SalesChannel::Delivery,
            PriceAdjustMode::PlusAmount,
            Some(20_000),
            None,
            0,
        ),
    ];
    let store =
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &rules, menu_id(11))
            .expect("compile");
    assert_eq!(
        store
            .catalog_for(SalesChannel::Delivery)
            .get(item_id(500))
            .map(|entry| entry.unit_price),
        Some(vnd(120_000))
    );
    let plain = compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &[], menu_id(11))
        .expect("compile");
    assert!(
        plain
            .catalog_for(SalesChannel::Delivery)
            .get(item_id(500))
            .is_none(),
        "no rule, no delivery price"
    );
}

#[test]
fn a_rule_that_would_price_below_zero_is_refused() {
    let items = [item(500, "Water")];
    let menus = [menu(10, None)];
    let placements = vec![placement(
        10,
        500,
        vec![price(SalesChannel::DineIn, 5_000)],
        true,
    )];
    let rules = [rule(
        10,
        SalesChannel::Delivery,
        PriceAdjustMode::PlusAmount,
        Some(-6_000),
        None,
        0,
    )];
    assert!(matches!(
        compile_menu_with_rules(&items, &menus, &placements, (&[], &[]), &rules, menu_id(10)),
        Err(CompileError::DerivedPrice { .. })
    ));
}
