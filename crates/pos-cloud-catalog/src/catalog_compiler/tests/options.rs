// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Options carry their rules on the link (ADR-0291): prices resolved per channel, per-item rules,
//! order, an option sold only as an option, and a legacy group compiling exactly as before.

use pos_proto::enums::SalesChannel;
use pos_proto::menu::{GroupPricingMode, OptionPriceMode};
use pos_proto::wire_enum::Open;

use super::{
    compile_menu, group, item, item_id, menu_id, modifier_group_id, pizzas_and_sizes, price, vnd,
};
use crate::catalog::{GroupAssignment, GroupOption, ModifierGroup, OptionOverride};

fn priced(n: u128, mode: OptionPriceMode, amount: Option<i64>, sort: i32) -> GroupOption {
    let mut option = GroupOption::inherit(item_id(n), sort);
    option.price_mode = Open::from_known(mode);
    option.price_amount = amount;
    option
}

/// "Size": 25 cm free and preselected, 30 cm at its item's price plus 10,000; required on the
/// Margherita and optional on the Marinara, where the 30 cm costs 5,000 more.
fn linked_sizes() -> ModifierGroup {
    let mut sizes = group(900, "Size", 1, 1, &[], &[]);
    let mut small = priced(600, OptionPriceMode::Free, None, 0);
    small.preselected = true;
    sizes.options = vec![
        priced(601, OptionPriceMode::ItemPlusAmount, Some(10_000), 1),
        small,
    ];
    let mut marinara = GroupAssignment::plain(item_id(501), 0);
    marinara.min_select = Some(0);
    marinara.option_overrides = vec![OptionOverride {
        menu_item_id: item_id(601),
        price_mode: None,
        price_amount: Some(15_000),
        price_bps: None,
        preselected: None,
    }];
    sizes.assignments = vec![GroupAssignment::plain(item_id(500), 0), marinara];
    sizes.pricing_mode = Open::from_known(GroupPricingMode::Sum);
    sizes.sync_legacy_lists();
    sizes
}

#[test]
fn a_linked_group_publishes_its_options_priced_for_the_channel_in_display_order() {
    let (items, menus, placements) = pizzas_and_sizes();
    let book = compile_menu(
        &items,
        &menus,
        &placements,
        &[linked_sizes()],
        &[],
        menu_id(10),
    )
    .expect("compile");
    let dine_in = book.catalog_for(SalesChannel::DineIn);
    let published = dine_in.modifier_groups().first().expect("the group");

    assert_eq!(
        published.member_menu_item_ids,
        vec![item_id(600), item_id(601)]
    );
    let prices: Vec<i64> = published
        .options
        .iter()
        .map(|option| option.price.amount_minor)
        .collect();
    assert_eq!(prices, vec![0, 50_000], "free, and 40,000 + 10,000");
    assert!(
        published
            .options
            .first()
            .is_some_and(|small| small.preselected)
    );
    assert_eq!(published.pricing_mode.known(), GroupPricingMode::Sum);
}

#[test]
fn one_group_is_required_on_one_item_and_optional_on_another_with_its_own_price() {
    let (items, menus, placements) = pizzas_and_sizes();
    let book = compile_menu(
        &items,
        &menus,
        &placements,
        &[linked_sizes()],
        &[],
        menu_id(10),
    )
    .expect("compile");
    let dine_in = book.catalog_for(SalesChannel::DineIn);

    let margherita = dine_in.get(item_id(500)).expect("margherita");
    assert!(
        margherita.modifier_assignments.is_empty(),
        "it takes the group as authored"
    );
    let marinara = dine_in.get(item_id(501)).expect("marinara");
    let own = marinara.modifier_assignments.first().expect("its own rule");
    assert_eq!(own.modifier_group_id, modifier_group_id(900));
    assert_eq!((own.min_select, own.max_select), (0, 1));
    let large = own.option_overrides.first().expect("the 30 cm override");
    assert_eq!(large.price, vnd(55_000));
}

#[test]
fn an_option_at_its_own_price_is_offered_where_its_item_is_not_sold_alone() {
    // "No onion" (700) is on no menu: a free preset note, kitchen only.
    let (items, menus, placements) = pizzas_and_sizes();
    let mut notes = group(901, "Notes", 0, 3, &[], &[500]);
    notes.options = vec![priced(700, OptionPriceMode::Free, None, 0)];
    notes.kitchen_only = true;
    notes.sync_legacy_lists();
    let mut items = items.to_vec();
    items.push(item(700, "No onion"));
    let book =
        compile_menu(&items, &menus, &placements, &[notes], &[], menu_id(10)).expect("compile");
    let dine_in = book.catalog_for(SalesChannel::DineIn);
    let note = dine_in.get(item_id(700)).expect("the note is carried");
    assert!(!note.standalone, "it is not sold as a line of its own");
    assert_eq!(note.unit_price, vnd(0));
    assert!(
        dine_in
            .modifier_groups()
            .first()
            .is_some_and(|group| group.kitchen_only)
    );
    let margherita = dine_in.get(item_id(500)).expect("margherita");
    assert!(margherita.standalone);
}

#[test]
fn groups_come_out_in_the_order_the_items_attachment_sets() {
    let (items, menus, placements) = pizzas_and_sizes();
    let mut first = group(950, "Second by id", 0, 1, &[600], &[]);
    first.assignments = vec![GroupAssignment::plain(item_id(500), -1)];
    let second = group(900, "First by id", 0, 1, &[601], &[500]);
    let book = compile_menu(
        &items,
        &menus,
        &placements,
        &[first, second],
        &[],
        menu_id(10),
    )
    .expect("compile");
    let margherita = book
        .catalog_for(SalesChannel::DineIn)
        .get(item_id(500))
        .expect("margherita")
        .modifier_group_ids
        .clone();
    assert_eq!(
        margherita,
        vec![modifier_group_id(950), modifier_group_id(900)]
    );
}

#[test]
fn a_legacy_group_compiles_with_no_options_and_no_assignment() {
    let (items, menus, placements) = pizzas_and_sizes();
    let legacy = group(900, "Size", 1, 1, &[600, 601], &[500, 501]);
    let book =
        compile_menu(&items, &menus, &placements, &[legacy], &[], menu_id(10)).expect("compile");
    let dine_in = book.catalog_for(SalesChannel::DineIn);
    let published = dine_in.modifier_groups().first().expect("the group");
    assert!(published.options.is_empty());
    assert!(!published.kitchen_only && !published.split);
    let json = serde_json::to_string(&book).expect("serialise");
    for absent in [
        "options",
        "pricing_mode",
        "standalone",
        "modifier_assignments",
    ] {
        assert!(
            !json.contains(absent),
            "a legacy book carries no `{absent}`"
        );
    }
}

#[test]
fn an_option_priced_from_an_item_the_channel_does_not_sell_is_not_offered_there() {
    let (items, menus, mut placements) = pizzas_and_sizes();
    // The delivery menu sells the Margherita and the 25 cm, not the 30 cm.
    for (row, minor) in [(0, 160_000), (2, 0)] {
        if let Some(existing) = placements.get_mut(row) {
            existing.prices.push(price(SalesChannel::Delivery, minor));
        }
    }
    let book = compile_menu(
        &items,
        &menus,
        &placements,
        &[linked_sizes()],
        &[],
        menu_id(10),
    )
    .expect("compile");
    let delivery = book.catalog_for(SalesChannel::Delivery);
    let published = delivery.modifier_groups().first().expect("the group");
    assert_eq!(
        published.member_menu_item_ids,
        vec![item_id(600)],
        "no 30 cm on delivery"
    );
}
