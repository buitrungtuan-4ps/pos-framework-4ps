// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The display categories a guest's menu is grouped by
//! ([ADR-0328](../../../../../docs/adr/0328-the-guest-menu-answer-names-each-dishs-display-category.md)).
//!
//! Read from the store's published `layout` node: the QR channel's plan, or the book's fallback
//! plan where the channel has none (`LayoutBook::plan_for`). Only top-level categories become chips;
//! a dish laid out in a sub-category or a child category, at any depth (ADR-0288), counts towards
//! the top-level category above it. A dish laid out twice is listed once, under the first category
//! in display order, and a category left holding no dish the guest can order on its own is left
//! out, so no chip leads nowhere.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use pos_proto::ids::{DisplayCategoryId, MenuItemId};
use pos_proto::text::DisplayName;
use pos_proto::{DisplayCategory, LayoutBook, SalesChannel};

/// One display category as the guest sees it: a chip above the menu.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(super) struct GuestCategory {
    pub(super) display_category_id: DisplayCategoryId,
    /// The category's name. A display category carries one name in the catalogue, with no
    /// per-language names, so every language reads it (ADR-0328 decision 3).
    pub(super) name: DisplayName,
}

/// The categories in display order, and the category each of `listed` falls under. A `layout`
/// node that is absent or does not parse reads as no categories: the menu is then one list.
pub(super) fn categories_of(
    effective: &serde_json::Value,
    listed: &BTreeSet<MenuItemId>,
) -> (Vec<GuestCategory>, BTreeMap<MenuItemId, DisplayCategoryId>) {
    let book: LayoutBook = effective
        .get("layout")
        .and_then(|node| serde_json::from_value(node.clone()).ok())
        .unwrap_or_default();
    let mut placed: BTreeMap<MenuItemId, DisplayCategoryId> = BTreeMap::new();
    let mut categories = Vec::new();
    for category in book.plan_for(SalesChannel::Qr).categories() {
        let mut holds_a_dish = false;
        for id in items_under(category) {
            if listed.contains(&id) && !placed.contains_key(&id) {
                placed.insert(id, category.display_category_id);
                holds_a_dish = true;
            }
        }
        if holds_a_dish {
            categories.push(GuestCategory {
                display_category_id: category.display_category_id,
                name: category.name.clone(),
            });
        }
    }
    (categories, placed)
}

/// Every item a category lays out, in display order: its own buttons, its sub-categories' buttons,
/// then its children's, depth first.
fn items_under(category: &DisplayCategory) -> Vec<MenuItemId> {
    let mut items: Vec<MenuItemId> = category
        .buttons
        .iter()
        .chain(
            category
                .subcategories
                .iter()
                .flat_map(|sub| sub.buttons.iter()),
        )
        .map(|button| button.menu_item_id)
        .collect();
    for child in &category.children {
        items.extend(items_under(child));
    }
    items
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use pos_proto::ids::MenuItemId;
    use serde_json::json;

    use super::categories_of;

    fn item(n: u8) -> MenuItemId {
        serde_json::from_value(json!(format!("01HZ00000000000000000000{n:02}"))).expect("an id")
    }

    fn button(n: u8) -> serde_json::Value {
        json!({ "menu_item_id": format!("01HZ00000000000000000000{n:02}"), "label": "Fake" })
    }

    fn category(id: &str, name: &str, buttons: &[u8]) -> serde_json::Value {
        json!({
            "display_category_id": id,
            "name": name,
            "buttons": buttons.iter().map(|n| button(*n)).collect::<Vec<_>>(),
        })
    }

    fn effective(layout: &serde_json::Value) -> serde_json::Value {
        json!({ "layout": layout })
    }

    const PIZZA: &str = "01HZ000000000000000000CA01";
    const DRINKS: &str = "01HZ000000000000000000CA02";
    const EMPTY: &str = "01HZ000000000000000000CA03";

    #[test]
    fn the_qr_plan_names_each_dish_under_its_first_category_in_order() {
        let mut drinks = category(DRINKS, "Fake drinks", &[3]);
        drinks["children"] = json!([category("01HZ000000000000000000CA04", "Fake teas", &[4])]);
        let layout = json!({ "channels": [{
            "sales_channel": "SALES_CHANNEL_QR",
            "plan": { "categories": [
                category(PIZZA, "Fake pizza", &[1, 2]),
                drinks,
                // Laid out again here and nowhere else: a chip that would lead nowhere.
                category(EMPTY, "Fake again", &[1, 9]),
            ] }
        }] });
        let listed: BTreeSet<MenuItemId> = [1, 2, 3, 4].into_iter().map(item).collect();
        let (categories, placed) = categories_of(&effective(&layout), &listed);
        let encoded = serde_json::to_value(&categories).expect("encode");
        assert_eq!(
            encoded,
            json!([
                { "display_category_id": PIZZA, "name": "Fake pizza" },
                { "display_category_id": DRINKS, "name": "Fake drinks" },
            ])
        );
        assert_eq!(placed[&item(1)].to_string(), PIZZA);
        assert_eq!(placed[&item(2)].to_string(), PIZZA);
        assert_eq!(placed[&item(3)].to_string(), DRINKS);
        // A child category's dish falls under its top-level category.
        assert_eq!(placed[&item(4)].to_string(), DRINKS);
        assert!(!placed.contains_key(&item(9)), "not a listed dish");
    }

    #[test]
    fn a_channel_with_no_plan_reads_the_fallback_and_no_layout_reads_none() {
        let layout = json!({
            "channels": [{
                "sales_channel": "SALES_CHANNEL_DINE_IN",
                "plan": { "categories": [category(DRINKS, "Fake till only", &[1])] }
            }],
            "fallback": { "categories": [category(PIZZA, "Fake pizza", &[1])] }
        });
        let listed: BTreeSet<MenuItemId> = [item(1)].into_iter().collect();
        let (categories, placed) = categories_of(&effective(&layout), &listed);
        assert_eq!(categories.len(), 1);
        assert_eq!(placed[&item(1)].to_string(), PIZZA);

        for document in [json!({}), json!({ "layout": "not a book" })] {
            let (categories, placed) = categories_of(&document, &listed);
            assert!(categories.is_empty() && placed.is_empty(), "{document}");
        }
    }
}
