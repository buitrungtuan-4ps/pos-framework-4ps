// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A combo compiles with every slot's options weighed for the split (ADR-0295 decision 4), its
//! unpriced options free (ADR-0291 decision 4), and its kind and overrides on the entry.

use pos_proto::enums::SalesChannel;
use pos_proto::locale::ComboTaxMode;
use pos_proto::menu::{ItemKind, OptionPriceMode};
use pos_proto::wire_enum::Open;

use super::{
    compile_menu, group, item, item_id, menu_id, modifier_group_id, placement, price, vnd,
};
use crate::catalog::{CatalogItem, GroupOption, ModifierGroup};

/// Combo A (800) at 75,000: a "Main" slot offering the Margherita (150,000 on the menu) and a
/// "Drink" slot offering a Coca (701) that is on no menu and weighs its authored 50,000.
fn combo_menu(coca_weight: Option<i64>) -> (Vec<CatalogItem>, Vec<ModifierGroup>) {
    let mut combo = item(800, "Combo A");
    combo.combo.kind = Open::from_known(ItemKind::Combo);
    combo.combo.combo_tax_mode = Open::from_known(ComboTaxMode::ComboItemRate);
    let items = vec![item(500, "Margherita"), item(701, "Coca"), combo];
    let mut main = group(910, "Main", 1, 1, &[], &[800]);
    main.options = vec![GroupOption::inherit(item_id(500), 0)];
    main.sync_legacy_lists();
    let mut drink = group(911, "Drink", 1, 1, &[], &[800]);
    let mut coca = GroupOption::inherit(item_id(701), 0);
    coca.price_mode = Open::from_known(OptionPriceMode::Free);
    coca.allocation_price = coca_weight;
    drink.options = vec![coca];
    drink.sync_legacy_lists();
    (items, vec![main, drink])
}

fn placements() -> Vec<crate::catalog::MenuPlacement> {
    vec![
        placement(10, 500, vec![price(SalesChannel::DineIn, 150_000)], true),
        placement(10, 800, vec![price(SalesChannel::DineIn, 75_000)], true),
    ]
}

#[test]
fn a_combos_slots_carry_their_weights_and_unpriced_options_are_free() {
    let (items, groups) = combo_menu(Some(50_000));
    let menus = [super::menu(10, None)];
    let book =
        compile_menu(&items, &menus, &placements(), &groups, &[], menu_id(10)).expect("compile");
    let dine_in = book.catalog_for(SalesChannel::DineIn);
    let combo = dine_in.get(item_id(800)).expect("the combo");
    assert_eq!(combo.kind.known(), ItemKind::Combo);
    assert_eq!(combo.combo_tax_mode.known(), ComboTaxMode::ComboItemRate);
    assert_eq!(combo.modifier_assignments.len(), 2, "one per slot");
    let main = combo
        .modifier_assignments
        .iter()
        .find(|slot| slot.modifier_group_id == modifier_group_id(910))
        .expect("the main slot");
    let pizza = main
        .option_overrides
        .first()
        .expect("the pizza, free in the combo");
    assert_eq!(
        pizza.price,
        vnd(0),
        "an unspecified price reads as free under a combo"
    );
    let weight = main.allocation_weights.first().expect("its weight");
    assert_eq!(
        (weight.menu_item_id, weight.allocation_weight),
        (item_id(500), vnd(150_000))
    );
    let drink = combo
        .modifier_assignments
        .iter()
        .find(|slot| slot.modifier_group_id == modifier_group_id(911))
        .expect("the drink slot");
    let coca = drink
        .allocation_weights
        .first()
        .expect("the authored weight");
    assert_eq!(coca.allocation_weight, vnd(50_000));
    let pizza_alone = dine_in.get(item_id(500)).expect("the pizza sold alone");
    assert!(pizza_alone.modifier_assignments.is_empty());
    assert_eq!(pizza_alone.kind.known(), ItemKind::Unspecified);
}

#[test]
fn an_option_with_no_weight_refuses_the_publish_naming_everything() {
    let (items, groups) = combo_menu(None);
    let menus = [super::menu(10, None)];
    let refused = compile_menu(&items, &menus, &placements(), &groups, &[], menu_id(10))
        .expect_err("no weight for the Coca");
    let message = refused.to_string();
    for named in [
        item_id(800).to_string(),
        modifier_group_id(911).to_string(),
        item_id(701).to_string(),
        "DINE_IN".to_owned(),
    ] {
        assert!(message.contains(&named), "{message} names {named}");
    }
}

/// The Coca in combo A's "Drink" slot at the item's price minus `amount`, on the combo only or on
/// the group.
fn coca_minus(amount: i64, on_combo: bool) -> (Vec<CatalogItem>, Vec<ModifierGroup>) {
    let (items, mut groups) = combo_menu(Some(50_000));
    if let Some(drink) = groups.get_mut(1) {
        let mode = Open::from_known(OptionPriceMode::ItemPlusAmount);
        if on_combo {
            drink.assignments = vec![crate::catalog::GroupAssignment {
                option_overrides: vec![crate::catalog::OptionOverride {
                    menu_item_id: item_id(701),
                    price_mode: Some(mode),
                    price_amount: Some(-amount),
                    price_bps: None,
                    preselected: None,
                }],
                ..crate::catalog::GroupAssignment::plain(item_id(800), 0)
            }];
        } else if let Some(coca) = drink.options.first_mut() {
            coca.price_mode = mode;
            coca.price_amount = Some(-amount);
        }
    }
    (items, groups)
}

fn placements_with_coca(coca: i64) -> Vec<crate::catalog::MenuPlacement> {
    let mut placed = placements();
    placed.push(placement(
        10,
        701,
        vec![price(SalesChannel::DineIn, coca)],
        true,
    ));
    placed
}

#[test]
fn a_slot_option_priced_below_zero_refuses_the_publish_naming_the_combo_slot_and_option() {
    let menus = [super::menu(10, None)];
    for on_combo in [false, true] {
        let (items, groups) = coca_minus(10_000, on_combo);
        let refused = compile_menu(
            &items,
            &menus,
            &placements_with_coca(0),
            &groups,
            &[],
            menu_id(10),
        )
        .expect_err("a Coca at −10,000 in the combo");
        let message = refused.to_string();
        assert!(message.contains("below zero"), "{message}");
        for named in [
            item_id(800).to_string(),
            modifier_group_id(911).to_string(),
            item_id(701).to_string(),
            "DINE_IN".to_owned(),
        ] {
            assert!(message.contains(&named), "{message} names {named}");
        }
    }
}

#[test]
fn a_slot_option_that_takes_money_off_but_stays_at_zero_or_more_compiles() {
    // The Coca sells at 25,000; minus 10,000 is 15,000 in the slot, which the split can take off.
    let (items, groups) = coca_minus(10_000, true);
    let menus = [super::menu(10, None)];
    let book = compile_menu(
        &items,
        &menus,
        &placements_with_coca(25_000),
        &groups,
        &[],
        menu_id(10),
    )
    .expect("compile");
    let combo = book
        .catalog_for(SalesChannel::DineIn)
        .get(item_id(800))
        .expect("the combo");
    let drink = combo
        .modifier_assignments
        .iter()
        .find(|slot| slot.modifier_group_id == modifier_group_id(911))
        .expect("the drink slot");
    let coca = drink
        .option_overrides
        .first()
        .expect("the Coca's own price");
    assert_eq!(coca.price, vnd(15_000));
}
