// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The layout read route ([ADR-0066](../../../../docs/adr/0066-cloud-catalog.md),
//! production-readiness **C4**).
//!
//! `GET /api/layout` serves how the till should group and order its buttons: the display categories,
//! their sub-categories, and each item's caption and grid slot, from the live
//! [`EdgeSession`](crate::app::EdgeSession) the config-pull rebuilds.
//!
//! # Its own route, because it is its own node
//!
//! The catalog compiles to two artifacts and ADR-0066 delivers them on two configuration nodes for a
//! reason: `menu` is what the domain reprices from and `layout` is what a screen draws, so a price
//! change relays no buttons and a button moving reprices nothing. Folding the plan into
//! `GET /api/menu` would re-entangle at the last hop what the whole design keeps apart.
//!
//! Until this route the `layout` node was authored in the console, validated by the cloud, versioned
//! into the config tree and published to the store — and read by nobody, so every till in the fleet
//! drew the flat price book whatever an operator arranged.
//!
//! # An empty plan is not an empty screen
//!
//! A store that has laid nothing out sends no categories, and the till draws the flat price book —
//! what it drew before this existed. That is the difference between "the console has arranged
//! nothing" and "the console has arranged nothing to show", and only the first is an ordinary state.
//!
//! # Captions, not prices
//!
//! A button carries the label an operator wrote, which may be shorter than the item's catalog name on
//! a crowded grid. It carries no price: the till already holds the price book keyed by
//! `menu_item_id`, and sending a second copy here would create two prices that can disagree.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use pos_ports::event_store::EventStore;
use pos_proto::display::{DisplayButton, DisplayCategory, DisplayPlan};
use pos_proto::ids::{DisplayCategoryId, DisplaySubcategoryId, MenuItemId};
use pos_proto::menu_screen::PublishedMenuScreen;
use pos_proto::text::DisplayName;

use crate::app::Edge;

/// The store's presentation plan for this channel, as the in-store UI reads it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct LayoutResponse {
    /// The display categories, in the order the console arranged them. Empty when nothing has been
    /// laid out, which the till reads as "draw the flat price book".
    categories: Vec<CategoryResponse>,
    /// The top-level category the order screen opens on, from the store's `menu_screen` node
    /// ([ADR-0312](../../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
    /// decision 3). Left out where the node names none, or names one that is not a top-level
    /// category of this plan: the till opens on the first tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    default_category_id: Option<DisplayCategoryId>,
    /// The top-level category whose buttons the till draws as a row above the tabs, and does not
    /// offer as a tab, from the same node. Left out where it names none, or one this plan does not
    /// hold at the top: no favourites row.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    favourites_category_id: Option<DisplayCategoryId>,
}

/// One display category: a tab or section on the till.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CategoryResponse {
    display_category_id: DisplayCategoryId,
    /// The name to show on the tab.
    name: DisplayName,
    /// Buttons placed directly under the category — a flat category has only these.
    buttons: Vec<ButtonResponse>,
    /// Nested sub-categories, in display order.
    subcategories: Vec<SubcategoryResponse>,
    /// The categories below this one, to any depth the cloud allows (ADR-0288). Left off when there
    /// are none. A sub-category the cloud mirrored from a child for older tills is not repeated in
    /// `subcategories`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    children: Vec<CategoryResponse>,
}

/// One display sub-category: a second grouping level with its own buttons.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SubcategoryResponse {
    display_subcategory_id: DisplaySubcategoryId,
    name: DisplayName,
    buttons: Vec<ButtonResponse>,
}

/// One item's button.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct ButtonResponse {
    /// The item this button orders — the id the price book from `GET /api/menu` carries. Layout
    /// names the item; the price book prices it; the two meet only here.
    menu_item_id: MenuItemId,
    /// The caption to show, which may be shorter than the item's catalog name.
    label: DisplayName,
    /// The button's zero-based column on a fixed grid, absent for a flowing layout where order alone
    /// places it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    column: Option<u16>,
    /// The button's zero-based row, absent for the same reason as `column`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    row: Option<u16>,
}

impl From<&DisplayButton> for ButtonResponse {
    fn from(button: &DisplayButton) -> Self {
        Self {
            menu_item_id: button.menu_item_id,
            label: button.label.clone(),
            column: button.position.map(|position| position.column),
            row: button.position.map(|position| position.row),
        }
    }
}

impl From<&DisplayCategory> for CategoryResponse {
    fn from(category: &DisplayCategory) -> Self {
        Self {
            display_category_id: category.display_category_id,
            name: category.name.clone(),
            buttons: category.buttons.iter().map(ButtonResponse::from).collect(),
            subcategories: category
                .subcategories
                .iter()
                .filter(|subcategory| {
                    !category.children.iter().any(|child| {
                        child.display_category_id.as_ulid()
                            == subcategory.display_subcategory_id.as_ulid()
                    })
                })
                .map(|subcategory| SubcategoryResponse {
                    display_subcategory_id: subcategory.display_subcategory_id,
                    name: subcategory.name.clone(),
                    buttons: subcategory
                        .buttons
                        .iter()
                        .map(ButtonResponse::from)
                        .collect(),
                })
                .collect(),
            children: category
                .children
                .iter()
                .map(CategoryResponse::from)
                .collect(),
        }
    }
}

/// Renders a plan for the wire.
fn respond_with(plan: &DisplayPlan, menu_screen: &PublishedMenuScreen) -> LayoutResponse {
    // Only an id the plan holds at the top: one for an archived or another store's category, or one
    // under another, is what an unset value is (ADR-0312 decision 3).
    let at_the_top = |id: Option<DisplayCategoryId>| {
        id.filter(|id| {
            plan.categories()
                .iter()
                .any(|category| category.display_category_id == *id)
        })
    };
    LayoutResponse {
        categories: plan
            .categories()
            .iter()
            .map(CategoryResponse::from)
            .collect(),
        default_category_id: at_the_top(menu_screen.default_category_id()),
        favourites_category_id: at_the_top(menu_screen.favourites_category_id()),
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/layout",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the published till layout"))),
    params(
        ("If-None-Match" = Option<String>, Header, description = "The ETag of the copy the till holds"),
    ),
    responses(
        (status = 200, body = LayoutResponse, description = "How the till groups and orders its buttons: the display categories, their \
                                      sub-categories, and each item's caption and grid slot. No prices. An \
                                      empty plan means the till draws the flat price book. \
                                      The ETag tags this body"),
        (status = 304, description = "If-None-Match names the current ETag: nothing changed, and no body is sent"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "published configuration",
))]
/// `GET /api/layout` — the store's published presentation plan, read from the live session.
pub(crate) async fn layout_plan<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let session = edge.session();
    (
        StatusCode::OK,
        Json(respond_with(&session.layout, &session.menu_screen)),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::respond_with;
    use pos_proto::display::{
        DisplayButton, DisplayCategory, DisplayPlan, DisplaySubcategory, GridPosition,
    };
    use pos_proto::ids::{DisplayCategoryId, DisplaySubcategoryId, MenuItemId};
    use pos_proto::menu_screen::PublishedMenuScreen;
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;

    fn button(seed: u128, position: Option<GridPosition>) -> DisplayButton {
        DisplayButton {
            menu_item_id: MenuItemId::new(Ulid::from_u128(seed)),
            label: DisplayName::new("Margherita"),
            position,
        }
    }

    #[test]
    fn a_store_that_has_laid_nothing_out_sends_no_categories() {
        // Not an error and not an empty screen: the till draws the flat price book, which is what it
        // drew before this route existed (C4).
        let response = respond_with(&DisplayPlan::new(), &PublishedMenuScreen::default());
        assert!(response.categories.is_empty());
    }

    #[test]
    fn a_categorys_buttons_and_subcategories_keep_the_order_the_console_arranged() {
        let plan = DisplayPlan::new().with(DisplayCategory {
            display_category_id: DisplayCategoryId::new(Ulid::from_u128(1)),
            name: DisplayName::new("Pizza"),
            buttons: vec![button(10, None), button(11, None)],
            subcategories: vec![DisplaySubcategory {
                display_subcategory_id: DisplaySubcategoryId::new(Ulid::from_u128(2)),
                name: DisplayName::new("Classics"),
                buttons: vec![button(12, None)],
            }],
            children: Vec::new(),
        });
        let response = respond_with(&plan, &PublishedMenuScreen::default());
        let category = response.categories.first().expect("one category");
        assert_eq!(category.name.as_str(), "Pizza");
        let ids: Vec<String> = category
            .buttons
            .iter()
            .map(|button| button.menu_item_id.to_string())
            .collect();
        assert_eq!(ids.len(), 2, "both buttons, in the arranged order");
        assert_eq!(ids[0], MenuItemId::new(Ulid::from_u128(10)).to_string());
        assert_eq!(
            category
                .subcategories
                .first()
                .expect("one sub-category")
                .buttons
                .len(),
            1
        );
    }

    #[test]
    fn a_grid_slot_survives_the_wire_and_a_flowing_button_carries_none() {
        // A terminal places by column and row; a tablet places by order. Sending `0, 0` for a flowing
        // button would pin every one of them to the top-left.
        let plan = DisplayPlan::new().with(DisplayCategory {
            display_category_id: DisplayCategoryId::new(Ulid::from_u128(1)),
            name: DisplayName::new("Pizza"),
            buttons: vec![
                button(10, Some(GridPosition { column: 2, row: 3 })),
                button(11, None),
            ],
            subcategories: Vec::new(),
            children: Vec::new(),
        });
        let response = respond_with(&plan, &PublishedMenuScreen::default());
        let buttons = &response.categories.first().expect("a category").buttons;
        assert_eq!(buttons[0].column, Some(2));
        assert_eq!(buttons[0].row, Some(3));
        assert_eq!(buttons[1].column, None);
        assert_eq!(buttons[1].row, None);
    }

    #[test]
    fn a_child_category_is_sent_as_children_and_its_mirror_is_not_repeated() {
        let mut drinks = DisplayCategory::flat(
            DisplayCategoryId::new(Ulid::from_u128(1)),
            DisplayName::new("Drinks"),
            Vec::new(),
        );
        let wine = DisplayCategory::flat(
            DisplayCategoryId::new(Ulid::from_u128(5)),
            DisplayName::new("Wine"),
            vec![button(12, None)],
        );
        drinks.subcategories = vec![
            DisplaySubcategory {
                display_subcategory_id: DisplaySubcategoryId::new(Ulid::from_u128(2)),
                name: DisplayName::new("Soft"),
                buttons: vec![button(11, None)],
            },
            // The cloud's mirror of Wine, for a till that predates `children`.
            DisplaySubcategory {
                display_subcategory_id: DisplaySubcategoryId::new(Ulid::from_u128(5)),
                name: DisplayName::new("Wine"),
                buttons: vec![button(12, None)],
            },
        ];
        drinks.children = vec![wine];
        let response = respond_with(
            &DisplayPlan::new().with(drinks),
            &PublishedMenuScreen::default(),
        );
        let category = response.categories.first().expect("one category");
        let names: Vec<&str> = category
            .subcategories
            .iter()
            .map(|subcategory| subcategory.name.as_str())
            .collect();
        assert_eq!(names, ["Soft"], "the mirror is dropped, the real one kept");
        assert_eq!(category.children.len(), 1);
        assert_eq!(category.children[0].buttons.len(), 1);
    }

    /// The opening and favourites categories reach the till only when the plan holds them at the
    /// top (ADR-0312 decision 3).
    #[test]
    fn the_menu_screens_categories_ride_only_when_the_plan_holds_them_at_the_top() {
        let top = DisplayCategoryId::new(Ulid::from_u128(1));
        let unknown = DisplayCategoryId::new(Ulid::from_u128(99));
        let plan = DisplayPlan::new().with(DisplayCategory::flat(
            top,
            DisplayName::new("Pizza"),
            Vec::new(),
        ));
        let chosen = PublishedMenuScreen {
            default_category_id: Some(top),
            favourites_category_id: Some(unknown),
        };
        let body = serde_json::to_value(respond_with(&plan, &chosen)).unwrap_or_default();
        assert_eq!(body["default_category_id"], top.to_string());
        assert!(body.get("favourites_category_id").is_none(), "{body}");
        let none = serde_json::to_value(respond_with(&plan, &PublishedMenuScreen::default()))
            .unwrap_or_default();
        assert!(none.get("default_category_id").is_none(), "{none}");
    }
}
