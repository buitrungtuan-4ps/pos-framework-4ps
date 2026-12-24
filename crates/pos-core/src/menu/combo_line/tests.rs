// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use pos_proto::ids::ModifierGroupId;
use pos_proto::locale::{ComboTaxMode, TaxRate, TaxRateTable};
use pos_proto::menu::{
    ItemKind, MenuAllocationWeight, MenuCatalog, MenuModifierAssignment, ModifierChoice,
};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::wire_enum::Open;
use pos_proto::{DisplayName, MenuEntry, MenuItemId, Quantity, SalesChannel, TaxClassId, Ulid};

use super::{ComboPricing, combo_line, without_component};
use crate::menu::ComboError;

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}
fn item(n: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(n))
}
fn slot(n: u128) -> ModifierGroupId {
    ModifierGroupId::new(Ulid::from_u128(n))
}
fn class(n: u128) -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(n))
}

/// Combo A (800, class 9 at 10 %) at 75,000: a main slot weighing the Pizza (500, food at 8 %) at
/// 100,000 and a drink slot weighing the Coca (701, drinks at 10 %) at 50,000.
fn book() -> (MenuEntry, MenuCatalog, TaxRateTable) {
    let weighed = |group: u128, option: u128, minor: i64| MenuModifierAssignment {
        modifier_group_id: slot(group),
        min_select: 1,
        max_select: 1,
        option_overrides: Vec::new(),
        allocation_weights: vec![MenuAllocationWeight {
            menu_item_id: item(option),
            allocation_weight: vnd(minor),
        }],
    };
    let mut combo = MenuEntry::new(
        item(800),
        DisplayName::new("Combo A"),
        vnd(75_000),
        class(9),
    );
    combo.kind = Open::from_known(ItemKind::Combo);
    combo.modifier_assignments = vec![weighed(910, 500, 100_000), weighed(911, 701, 50_000)];
    let menu = MenuCatalog::new()
        .with(combo.clone())
        .with(MenuEntry::new(
            item(500),
            DisplayName::new("Pizza A"),
            vnd(100_000),
            class(1),
        ))
        .with(MenuEntry::new(
            item(701),
            DisplayName::new("Coca"),
            vnd(50_000),
            class(2),
        ))
        .with(MenuEntry::new(
            item(830),
            DisplayName::new("Cheese"),
            vnd(20_000),
            class(1),
        ));
    let rates = TaxRateTable::new()
        .with(class(1), SalesChannel::DineIn, TaxRate::from_percent(8))
        .with(class(2), SalesChannel::DineIn, TaxRate::from_percent(10))
        .with(class(9), SalesChannel::DineIn, TaxRate::from_percent(10));
    (combo, menu, rates)
}

fn choice(n: u128, group: Option<u128>, parent: Option<u16>, minor: i64) -> ModifierChoice {
    ModifierChoice {
        menu_item_id: item(n),
        modifier_group_id: group.map(slot),
        quantity: 1,
        parent_index: parent,
        unit_price: vnd(minor),
        display_name: DisplayName::new("x"),
    }
}

fn pricing<'a>(menu: &'a MenuCatalog, rates: &'a TaxRateTable) -> ComboPricing<'a> {
    ComboPricing {
        menu,
        rates,
        sales_channel: SalesChannel::DineIn,
        store_mode: ComboTaxMode::Unspecified,
    }
}

#[test]
fn the_owners_combo_records_its_shares_and_taxes_each_at_its_class() {
    let (combo, menu, rates) = book();
    // Extra cheese (20,000) on the pizza: off the top, back onto the pizza's share.
    let choices = [
        choice(500, Some(910), None, 0),
        choice(830, None, Some(0), 20_000),
        choice(701, Some(911), None, 0),
    ];
    let one = Quantity::from_whole(1).unwrap();
    let line = combo_line(&combo, &choices, one, vnd(95_000), pricing(&menu, &rates))
        .unwrap()
        .expect("a combo");
    assert_eq!(line.combo_tax_mode, ComboTaxMode::AllocateByStandalonePrice);
    let shares: Vec<_> = line
        .component_shares
        .iter()
        .map(|share| {
            (
                share.menu_item_id,
                share.extras_amount,
                share.allocated_amount,
            )
        })
        .collect();
    assert_eq!(
        shares,
        vec![
            (item(500), vnd(20_000), vnd(70_000)),
            (item(701), vnd(0), vnd(25_000))
        ]
    );
    let parts: Vec<_> = line
        .tax_parts
        .iter()
        .map(|part| (part.tax_class_id, part.tax_rate, part.line_total))
        .collect();
    assert_eq!(
        parts,
        vec![
            (class(1), TaxRate::from_percent(8).as_ratio(), vnd(70_000)),
            (class(2), TaxRate::from_percent(10).as_ratio(), vnd(25_000)),
        ]
    );
}

#[test]
fn the_combos_own_mode_wins_and_the_shares_are_recorded_anyway() {
    let (mut combo, menu, rates) = book();
    combo.combo_tax_mode = Open::from_known(ComboTaxMode::ComboItemRate);
    let choices = [
        choice(500, Some(910), None, 0),
        choice(701, Some(911), None, 0),
    ];
    let two = Quantity::from_whole(2).unwrap();
    let line = combo_line(&combo, &choices, two, vnd(150_000), pricing(&menu, &rates))
        .unwrap()
        .expect("a combo");
    assert_eq!(line.combo_tax_mode, ComboTaxMode::ComboItemRate);
    assert_eq!(line.tax_parts.len(), 1);
    assert_eq!(
        line.tax_parts.first().map(|part| part.tax_class_id),
        Some(class(9))
    );
    let total: i64 = line
        .component_shares
        .iter()
        .map(|share| share.allocated_amount.amount_minor)
        .sum();
    assert_eq!(total, 150_000);
}

#[test]
fn a_standard_item_is_no_combo_and_a_component_without_a_weight_is_refused() {
    let (combo, menu, rates) = book();
    let one = Quantity::from_whole(1).unwrap();
    let pizza = menu.get(item(500)).unwrap();
    assert_eq!(
        combo_line(pizza, &[], one, vnd(100_000), pricing(&menu, &rates)),
        Ok(None)
    );
    let stray = [choice(830, Some(910), None, 0)];
    assert_eq!(
        combo_line(&combo, &stray, one, vnd(75_000), pricing(&menu, &rates)),
        Err(ComboError::NoWeight)
    );
}

#[test]
fn voiding_a_component_drops_it_and_what_was_chosen_under_it() {
    // Pizza (cheese under it), Coca (ice under it): void the Coca, component 1.
    let mut coca = choice(701, Some(911), None, 0);
    coca.quantity = 2;
    let choices = [
        choice(500, Some(910), None, 0),
        choice(830, None, Some(0), 20_000),
        coca,
        choice(903, None, Some(2), 0),
    ];
    let (kept, flat) = without_component(&choices, 1).expect("a component");
    let ids: Vec<_> = kept
        .iter()
        .map(|c| (c.menu_item_id, c.parent_index))
        .collect();
    assert_eq!(ids, vec![(item(500), None), (item(830), Some(0))]);
    // Flat list: pizza, cheese, coca x2, ice x2 (once per coca).
    assert_eq!(flat, vec![true, true, false, false, false, false]);
    let (kept, _) = without_component(&choices, 0).expect("a component");
    let ids: Vec<_> = kept
        .iter()
        .map(|c| (c.menu_item_id, c.parent_index))
        .collect();
    assert_eq!(ids, vec![(item(701), None), (item(903), Some(0))]);
    assert!(without_component(&choices, 2).is_none());
}
