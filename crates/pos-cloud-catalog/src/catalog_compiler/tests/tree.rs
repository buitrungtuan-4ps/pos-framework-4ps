//! The display tree and the menu depth limit (ADR-0288).

use pos_proto::enums::SalesChannel;

use super::{display_category, display_category_id, item_id, layout_button, menu, menu_id};
use crate::catalog::DisplayCategory;
use crate::catalog_compiler::{
    CompileError, MAX_DISPLAY_DEPTH, MAX_MENU_DEPTH, compile_layout_book, compile_menu,
    would_be_too_deep,
};
use crate::registry::EntityStatus;

fn child(n: u128, parent: u128, name: &str) -> DisplayCategory {
    let mut category = display_category(n, name, EntityStatus::Active);
    category.parent_display_category_id = Some(display_category_id(parent));
    category
}

/// Drinks (10) > Wine (11) > Red (12), and Pizza (20) at the top.
fn drinks_tree() -> Vec<DisplayCategory> {
    vec![
        display_category(10, "Drinks", EntityStatus::Active),
        child(11, 10, "Wine"),
        child(12, 11, "Red"),
        display_category(20, "Pizza", EntityStatus::Active),
    ]
}

#[test]
fn a_category_with_a_parent_compiles_as_a_child_at_any_depth() {
    let buttons = [
        layout_button(SalesChannel::DineIn, 20, None, 500, "Margherita", None, 0),
        layout_button(SalesChannel::DineIn, 10, None, 600, "Water", None, 1),
        layout_button(SalesChannel::DineIn, 12, None, 700, "Chianti", None, 2),
    ];
    let book = compile_layout_book(&drinks_tree(), &[], &buttons);
    let roots = book.plan_for(SalesChannel::DineIn).categories();
    let names: Vec<&str> = roots.iter().map(|root| root.name.as_str()).collect();
    assert_eq!(names, ["Pizza", "Drinks"], "only the top level is a tab");

    let drinks = &roots[1];
    assert_eq!(drinks.buttons.len(), 1);
    let wine = &drinks.children[0];
    assert_eq!(wine.name.as_str(), "Wine");
    assert!(wine.buttons.is_empty(), "Wine has no button of its own");
    let red = &wine.children[0];
    assert_eq!(red.buttons[0].menu_item_id, item_id(700));
}

#[test]
fn an_older_till_still_sees_every_button_through_the_mirrored_subcategories() {
    let buttons = [
        layout_button(SalesChannel::DineIn, 10, None, 600, "Water", None, 1),
        layout_button(SalesChannel::DineIn, 11, None, 650, "House white", None, 2),
        layout_button(SalesChannel::DineIn, 12, None, 700, "Chianti", None, 3),
    ];
    let book = compile_layout_book(&drinks_tree(), &[], &buttons);
    let drinks = &book.plan_for(SalesChannel::DineIn).categories()[0];
    assert_eq!(drinks.subcategories.len(), 1, "one mirror per child");
    let mirror = &drinks.subcategories[0];
    assert_eq!(
        mirror.display_subcategory_id.as_ulid(),
        display_category_id(11).as_ulid(),
        "the mirror carries the child's id, so a newer till can skip it"
    );
    let items: Vec<_> = mirror.buttons.iter().map(|b| b.menu_item_id).collect();
    assert_eq!(
        items,
        [item_id(650), item_id(700)],
        "the child's whole subtree"
    );
}

#[test]
fn a_flat_layout_compiles_exactly_as_before() {
    let categories = [
        display_category(10, "Drinks", EntityStatus::Active),
        display_category(20, "Pizza", EntityStatus::Active),
    ];
    let buttons = [
        layout_button(SalesChannel::DineIn, 20, None, 500, "Margherita", None, 0),
        layout_button(SalesChannel::DineIn, 10, None, 600, "Water", None, 1),
    ];
    let book = compile_layout_book(&categories, &[], &buttons);
    let json = serde_json::to_string(&book).expect("serialise");
    assert!(!json.contains("children"), "no tree, no new field: {json}");
}

#[test]
fn a_category_on_a_cycle_under_an_archived_parent_or_too_deep_is_skipped() {
    let mut categories = vec![
        display_category(1, "L1", EntityStatus::Active),
        child(2, 1, "L2"),
        child(3, 2, "L3"),
        child(4, 3, "L4"),
        child(5, 4, "L5 is one too deep"),
        // A loop the write rule would have refused, stored anyway.
        child(30, 31, "loop a"),
        child(31, 30, "loop b"),
        display_category(40, "archived", EntityStatus::Archived),
        child(41, 40, "under archived"),
    ];
    categories.push(child(42, 99, "unknown parent"));
    let buttons: Vec<_> = [1, 2, 3, 4, 5, 30, 31, 41, 42]
        .into_iter()
        .map(|c| layout_button(SalesChannel::DineIn, c, None, 1000 + c, "x", None, 0))
        .collect();
    let book = compile_layout_book(&categories, &[], &buttons);
    let roots = book.plan_for(SalesChannel::DineIn).categories();
    assert_eq!(roots.len(), 1, "only L1 is reachable from a live root");
    let mut depth = 1;
    let mut node = &roots[0];
    while let Some(next) = node.children.first() {
        depth += 1;
        node = next;
    }
    assert_eq!(depth, MAX_DISPLAY_DEPTH);
}

#[test]
fn a_menu_chain_longer_than_the_limit_is_refused_at_compile_and_at_the_write() {
    let length = u128::try_from(MAX_MENU_DEPTH).expect("small") + 1;
    // Menu 1 is the root; menu n inherits from n - 1.
    let menus: Vec<_> = (1..=length)
        .map(|n| menu(n, (n > 1).then(|| n - 1)))
        .collect();
    assert_eq!(
        compile_menu(&[], &menus, &[], &[], &[], menu_id(length)),
        Err(CompileError::InheritanceTooDeep(menu_id(length)))
    );
    assert!(
        compile_menu(&[], &menus, &[], &[], &[], menu_id(length - 1)).is_ok(),
        "exactly the limit compiles"
    );
    assert!(would_be_too_deep(
        &menus[..usize::try_from(length - 1).expect("small")],
        menu_id(length),
        menu_id(length - 1)
    ));
    assert!(!would_be_too_deep(&menus, menu_id(length), menu_id(1)));
}

/// A category's own `sort` orders it among its siblings before its buttons do (ADR-0312 decision 1),
/// at the top and below it; siblings with the same `sort` keep the order their buttons give them.
#[test]
fn a_categorys_own_sort_orders_it_among_its_siblings() {
    let mut categories = drinks_tree();
    categories.push(child(13, 10, "Beer"));
    let buttons = [
        layout_button(SalesChannel::DineIn, 20, None, 500, "Margherita", None, 0),
        layout_button(SalesChannel::DineIn, 11, None, 600, "House white", None, 1),
        layout_button(SalesChannel::DineIn, 13, None, 700, "Lager", None, 2),
    ];
    let unordered = compile_layout_book(&categories, &[], &buttons);
    let tabs = |book: &pos_proto::LayoutBook| -> Vec<String> {
        book.plan_for(SalesChannel::DineIn)
            .categories()
            .iter()
            .map(|root| root.name.as_str().to_owned())
            .collect()
    };
    assert_eq!(tabs(&unordered), ["Pizza", "Drinks"], "no sort: as before");

    for category in &mut categories {
        match category.name.as_str() {
            "Pizza" => category.sort = 2,
            "Drinks" => category.sort = 1,
            "Beer" => category.sort = -1,
            _ => {}
        }
    }
    let ordered = compile_layout_book(&categories, &[], &buttons);
    assert_eq!(tabs(&ordered), ["Drinks", "Pizza"]);
    let drinks = &ordered.plan_for(SalesChannel::DineIn).categories()[0];
    let children: Vec<&str> = drinks
        .children
        .iter()
        .map(|child| child.name.as_str())
        .collect();
    assert_eq!(
        children,
        ["Beer", "Wine"],
        "a child's sort orders it under its parent"
    );
}
