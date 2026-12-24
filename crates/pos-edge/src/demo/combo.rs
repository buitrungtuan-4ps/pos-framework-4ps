// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The demo store's one combo
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 6, [ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)):
//! a lunch set of a main and a drink, so `just run-edge` and the browser gate have a combo to sell.
//!
//! Its dishes are items of their own, offered only inside the set (`standalone: false`). Reusing the
//! salad or the iced tea would have made them group members, and a group member leaves the till's
//! grid and the guest's menu, which every flow that adds a salad depends on. Their names avoid every
//! word a flow searches for, so a search still leaves the one item it always did.
//!
//! It sets no `combo_component_void` of its own: the store's rule applies, which by default voids
//! the set whole, and an unsent set is removed like any unsent line.

use std::collections::BTreeMap;

use pos_proto::ids::{MenuItemId, ModifierGroupId};
use pos_proto::menu::{
    ItemKind, MenuAllocationWeight, MenuCatalog, MenuEntry, MenuModifierAssignment,
    MenuModifierGroup, MenuOption,
};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use crate::app::EdgeSession;

/// The combo's item id.
pub(super) const LUNCH_SET: u128 = 110;

/// A name in English, Vietnamese and Japanese; the English is also the fallback.
type Names = [&'static str; 3];

/// One slot: its group id, its names, and each dish's item id, names and standalone price, which is
/// what the dish weighs when the set's price is split.
struct Slot {
    group: u128,
    names: Names,
    dishes: [(u128, Names, i64); 2],
}

const MAIN: Slot = Slot {
    group: 710,
    names: ["Main", "Món chính", "メイン"],
    dishes: [
        (250, ["Fried rice", "Cơm chiên", "チャーハン"], 79_000),
        (251, ["Spring rolls", "Chả giò", "春巻き"], 59_000),
    ],
};

const DRINK: Slot = Slot {
    group: 711,
    names: ["Drink", "Đồ uống", "ドリンク"],
    dishes: [
        (260, ["Lime soda", "Soda chanh", "ライムソーダ"], 35_000),
        (261, ["Hot coffee", "Cà phê nóng", "ホットコーヒー"], 29_000),
    ],
};

/// `catalog`, with a lunch set at 99,000₫: one main and one drink, each slot required.
pub(super) fn with_lunch_set(catalog: MenuCatalog) -> MenuCatalog {
    let mut set = entry(
        LUNCH_SET,
        ["Lunch set", "Suất ăn trưa", "ランチセット"],
        99_000,
    )
    .with_modifier_groups(vec![group_id(MAIN.group), group_id(DRINK.group)]);
    set.kind = Open::from_known(ItemKind::Combo);
    set.modifier_assignments = vec![assignment(&MAIN), assignment(&DRINK)];
    let mut catalog = catalog.with(set);
    for slot in [&MAIN, &DRINK] {
        for (id, names, price) in slot.dishes {
            catalog = catalog.with(MenuEntry {
                standalone: false,
                ..entry(id, names, price)
            });
        }
        catalog = catalog.with_modifier_group(group(slot));
    }
    catalog
}

fn vnd(amount: i64) -> Money {
    Money::new(CurrencyCode::VND, amount)
}

fn item_id(n: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(n))
}

fn group_id(n: u128) -> ModifierGroupId {
    ModifierGroupId::new(Ulid::from_u128(n))
}

fn translations([en, vi, ja]: Names) -> BTreeMap<String, DisplayName> {
    [("en", en), ("vi", vi), ("ja", ja)]
        .into_iter()
        .map(|(locale, name)| (locale.to_owned(), DisplayName::new(name)))
        .collect()
}

fn entry(id: u128, names: Names, price: i64) -> MenuEntry {
    MenuEntry::new(
        item_id(id),
        DisplayName::new(names[0]),
        vnd(price),
        EdgeSession::standard_tax_class(),
    )
    .with_name_translations(translations(names))
}

/// The slot's group: choose exactly one, each dish free inside the set.
fn group(slot: &Slot) -> MenuModifierGroup {
    let mut group = MenuModifierGroup::new(
        group_id(slot.group),
        DisplayName::new(slot.names[0]),
        (1, 1),
        slot.dishes.iter().map(|dish| item_id(dish.0)).collect(),
    );
    group.display_name_translations = translations(slot.names);
    group.options = slot
        .dishes
        .iter()
        .map(|dish| MenuOption {
            menu_item_id: item_id(dish.0),
            price: vnd(0),
            preselected: false,
            max_quantity: 1,
        })
        .collect();
    group
}

/// The set's rule for the slot, with what each dish weighs in the split.
fn assignment(slot: &Slot) -> MenuModifierAssignment {
    MenuModifierAssignment {
        modifier_group_id: group_id(slot.group),
        min_select: 1,
        max_select: 1,
        option_overrides: Vec::new(),
        allocation_weights: slot
            .dishes
            .iter()
            .map(|dish| MenuAllocationWeight {
                menu_item_id: item_id(dish.0),
                allocation_weight: vnd(dish.2),
            })
            .collect(),
    }
}
