// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The demo store's large-menu profile: a real menu's size, 96 dishes in eight display categories,
//! arranged on the `layout` node, so the browser gate and the tap budget can drive the order screen
//! a real store sees (ADR-0312) rather than the six-item book every other profile sells.

use pos_proto::display::{DisplayButton, DisplayCategory, DisplayPlan, LayoutBook};
use pos_proto::ids::{DisplayCategoryId, MenuItemId};
use pos_proto::menu::{MenuBook, MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

use crate::app::EdgeSession;

/// Whether this demo store sells a large menu — `POS_DEMO_PROFILE=large-menu`, or
/// `large-menu-favourites`, which also publishes a `menu_screen` node ([`favourites`]).
fn large_menu() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| {
        profile.eq_ignore_ascii_case("large-menu")
            || profile.eq_ignore_ascii_case("large-menu-favourites")
    })
}

/// Whether the large menu also has a favourites row and opens on its Drinks tab
/// (`POS_DEMO_PROFILE=large-menu-favourites`, ADR-0312 decision 3).
fn favourites() -> bool {
    std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("large-menu-favourites"))
}

/// The favourites category: a ninth display category, after the eight.
const FAVOURITES: u128 = FIRST_CATEGORY + 8;

/// The tab the favourites profile opens on: Drinks.
const OPENING: u128 = FIRST_CATEGORY + 6;

/// The eight categories, in the order the till's tabs show them, with how each names its dishes.
const CATEGORIES: [&str; 8] = [
    "Pizza", "Pasta", "Salad", "Starters", "Mains", "Desserts", "Drinks", "Wine",
];

/// Dishes per category: 8 × 12 = 96, inside the 80–120 a real menu has.
const PER_CATEGORY: u128 = 12;

/// The first item id; ids run on from here, clear of every other profile's.
const FIRST_ITEM: u128 = 5_000;

/// The first display category id.
const FIRST_CATEGORY: u128 = 6_000;

fn item_id(category: u128, index: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(FIRST_ITEM + category * 100 + index))
}

/// Every dish, priced from 29,000₫ up in steps of 10,000₫ within its category.
fn catalog() -> MenuCatalog {
    let tax_class = EdgeSession::standard_tax_class();
    let mut catalog = MenuCatalog::new();
    for (category, name) in (0_u128..).zip(CATEGORIES) {
        for index in 0..PER_CATEGORY {
            let price = 29_000 + i64::try_from(index).unwrap_or(0) * 10_000;
            catalog = catalog.with(MenuEntry::new(
                item_id(category, index),
                DisplayName::new(format!("{name} {}", index + 1)),
                Money::new(CurrencyCode::VND, price),
                tax_class,
            ));
        }
    }
    catalog
}

/// The favourites row: the first dish of every other category, four in all.
fn favourites_category() -> DisplayCategory {
    DisplayCategory::flat(
        DisplayCategoryId::new(Ulid::from_u128(FAVOURITES)),
        DisplayName::new("Favourites"),
        (0_u128..)
            .zip(CATEGORIES)
            .step_by(2)
            .map(|(category, name)| DisplayButton {
                menu_item_id: item_id(category, 0),
                label: DisplayName::new(format!("{name} 1")),
                position: None,
            })
            .collect(),
    )
}

/// One tab per category, its dishes in order, flowing (no grid slot).
fn plan() -> DisplayPlan {
    DisplayPlan::from_categories(
        (0_u128..)
            .zip(CATEGORIES)
            .map(|(category, name)| {
                DisplayCategory::flat(
                    DisplayCategoryId::new(Ulid::from_u128(FIRST_CATEGORY + category)),
                    DisplayName::new(name),
                    (0..PER_CATEGORY)
                        .map(|index| DisplayButton {
                            menu_item_id: item_id(category, index),
                            label: DisplayName::new(format!("{name} {}", index + 1)),
                            position: None,
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// On its profile, replaces the menu with the large one and lays it out, for every channel.
pub(super) fn publish_on_its_profile(document: &mut serde_json::Value) {
    if !large_menu() {
        return;
    }
    let menu = MenuBook::new().with_fallback(catalog());
    let plan = if favourites() {
        plan().with(favourites_category())
    } else {
        plan()
    };
    let layout = LayoutBook::new().with_fallback(plan);
    if favourites()
        && let Some(object) = document.as_object_mut()
    {
        object.insert(
            "menu_screen".to_owned(),
            serde_json::json!({
                "default_category_id": Ulid::from_u128(OPENING).to_string(),
                "favourites_category_id": Ulid::from_u128(FAVOURITES).to_string(),
            }),
        );
    }
    if let (Some(object), Ok(menu), Ok(layout)) = (
        document.as_object_mut(),
        serde_json::to_value(menu),
        serde_json::to_value(layout),
    ) {
        object.insert("menu".to_owned(), menu);
        object.insert("layout".to_owned(), layout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_large_menu_lays_out_every_dish_it_sells_in_eight_tabs() {
        let plan = plan();
        assert_eq!(plan.categories().len(), 8);
        let laid_out: usize = plan
            .categories()
            .iter()
            .map(|category| category.buttons.len())
            .sum();
        assert_eq!(laid_out, 96);
        let catalog = catalog();
        for category in plan.categories() {
            for button in &category.buttons {
                assert!(
                    catalog.get(button.menu_item_id).is_some(),
                    "{:?}",
                    button.menu_item_id
                );
            }
        }
    }
}
