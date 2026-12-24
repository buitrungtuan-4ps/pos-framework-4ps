// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The menu wire types' tests, beside [`super`] rather than inside it.

use std::collections::BTreeMap;

use super::{MenuBook, MenuCatalog, MenuCourse, MenuEntry, MenuModifierGroup, PriceListCode};
use crate::enums::SalesChannel;
use crate::ids::{CourseId, MenuItemId, ModifierGroupId, TaxClassId};
use crate::money::{CurrencyCode, Money};
use crate::text::DisplayName;
use crate::ulid::Ulid;

fn item(n: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(n))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn food_class() -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(1))
}

fn margherita() -> MenuEntry {
    MenuEntry::new(
        item(500),
        DisplayName::new("Margherita"),
        vnd(150_000),
        food_class(),
    )
}

#[test]
fn a_catalog_finds_an_item_it_carries_and_not_one_it_does_not() {
    let catalog = MenuCatalog::new().with(margherita());
    assert_eq!(catalog.len(), 1);
    assert!(!catalog.is_empty());

    let found = catalog.get(item(500)).expect("the store carries it");
    assert_eq!(found.unit_price, vnd(150_000));
    assert_eq!(found.display_name.as_str(), "Margherita");

    assert!(
        catalog.get(item(999)).is_none(),
        "an item the store does not carry is not found — the caller refuses it, never guesses"
    );
}

#[test]
fn an_empty_catalog_is_the_no_menu_published_state() {
    let catalog = MenuCatalog::new();
    assert!(catalog.is_empty());
    assert!(catalog.get(item(500)).is_none());
}

#[test]
fn an_entry_is_available_unless_marked_out_of_stock() {
    assert!(
        margherita().available,
        "an item on the menu is for sale by default"
    );
    assert!(
        !margherita().out_of_stock().available,
        "an 86'd item is not"
    );
}

#[test]
fn a_catalog_round_trips_through_json() {
    let catalog = MenuCatalog::new().with(margherita()).with(
        MenuEntry::new(
            item(501),
            DisplayName::new("Coke"),
            vnd(30_000),
            food_class(),
        )
        .out_of_stock(),
    );

    let json = serde_json::to_string(&catalog).expect("serialise");
    let back: MenuCatalog = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, catalog);
}

#[test]
fn available_defaults_to_true_when_the_document_omits_it() {
    // A cloud that publishes only the fields it needs must not accidentally 86 an item by
    // leaving `available` out: an item present on the menu is for sale.
    let json = format!(
        r#"{{"items":[{{"menu_item_id":"{}","display_name":"Pho","unit_price":{{"currency_code":"VND","amount_minor":80000}},"tax_class_id":"{}"}}]}}"#,
        item(500),
        food_class()
    );
    let catalog: MenuCatalog = serde_json::from_str(&json).expect("deserialise");
    assert!(
        catalog.get(item(500)).expect("present").available,
        "an omitted `available` field means the item is for sale"
    );
}

#[test]
fn an_unknown_field_does_not_make_the_catalog_unusable() {
    // A newer cloud adds a field a store has not learned, to an entry. The store must still apply
    // the menu, or it stops being manageable — the same forward-compatibility rule the event
    // envelope and the locale pack follow. The future field is placed on the entry (not inside the
    // strict `Money` shape, which is a different contract that rejects unknown fields).
    let json = format!(
        r#"{{"items":[{{"a_field_from_the_future":true,"menu_item_id":"{}","display_name":"Margherita","unit_price":{{"currency_code":"VND","amount_minor":150000}},"tax_class_id":"{}","available":true}}]}}"#,
        item(500),
        food_class()
    );
    let back: MenuCatalog = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(
        back,
        MenuCatalog::new().with(margherita()),
        "an unknown field must not make a menu catalog unusable, nor change what it means"
    );
}

fn priced(price: i64) -> MenuEntry {
    MenuEntry::new(
        item(500),
        DisplayName::new("Margherita"),
        vnd(price),
        food_class(),
    )
}

#[test]
fn a_menu_book_prices_a_channel_specifically_and_falls_back_otherwise() {
    // Dine-in has its own price; delivery has none, so it takes the fallback. This is the whole
    // point of the book: one item, different money per channel, with the tested reprice contract
    // untouched.
    let book = MenuBook::new()
        .with(
            SalesChannel::DineIn,
            MenuCatalog::new().with(priced(150_000)),
        )
        .with_fallback(MenuCatalog::new().with(priced(170_000)));

    assert_eq!(
        book.catalog_for(SalesChannel::DineIn)
            .get(item(500))
            .expect("dine-in")
            .unit_price,
        vnd(150_000),
        "the channel's own catalog wins"
    );
    assert_eq!(
        book.catalog_for(SalesChannel::Delivery)
            .get(item(500))
            .expect("fallback")
            .unit_price,
        vnd(170_000),
        "a channel with no row of its own takes the fallback"
    );
    assert!(!book.is_empty());
}

#[test]
fn an_empty_menu_book_prices_nothing_anywhere() {
    let book = MenuBook::new();
    assert!(book.is_empty());
    assert!(
        book.catalog_for(SalesChannel::DineIn).is_empty(),
        "with no rows and no fallback, every channel gets an empty catalog and refuses every line"
    );
}

#[test]
fn a_menu_book_round_trips_through_json() {
    let book = MenuBook::new()
        .with(
            SalesChannel::DineIn,
            MenuCatalog::new().with(priced(150_000)),
        )
        .with(
            SalesChannel::Delivery,
            MenuCatalog::new().with(priced(180_000)),
        )
        .with_fallback(MenuCatalog::new().with(priced(160_000)));

    let json = serde_json::to_string(&book).expect("serialise");
    let back: MenuBook = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, book);
}

#[test]
fn a_vendor_s_price_list_prices_its_orders_and_anything_else_falls_back_to_the_channel() {
    // ADR-0300 decision 4: one app's list at base + 20 %, the channel at base + 18 %.
    let app_a = PriceListCode::parse("APP_A").expect("a code");
    let app_b = PriceListCode::parse("APP_B").expect("a code");
    let book = MenuBook::new()
        .with(
            SalesChannel::Delivery,
            MenuCatalog::new().with(priced(177_000)),
        )
        .with_price_list(
            SalesChannel::Delivery,
            app_a.clone(),
            MenuCatalog::new().with(priced(180_000)),
        );
    let price = |channel, code: Option<&PriceListCode>| {
        book.catalog_for_price_list(channel, code)
            .get(item(500))
            .map(|entry| entry.unit_price)
    };
    assert_eq!(
        price(SalesChannel::Delivery, Some(&app_a)),
        Some(vnd(180_000))
    );
    assert_eq!(
        price(SalesChannel::Delivery, Some(&app_b)),
        Some(vnd(177_000)),
        "a list the book does not carry is the channel's price"
    );
    assert_eq!(price(SalesChannel::Delivery, None), Some(vnd(177_000)));
    assert_eq!(
        price(SalesChannel::DineIn, Some(&app_a)),
        None,
        "a list answers only under its own channel"
    );
    let json = serde_json::to_value(&book).expect("serialise");
    assert_eq!(
        json.pointer("/price_lists/0/price_list_code")
            .and_then(serde_json::Value::as_str),
        Some("APP_A")
    );
    let back: MenuBook = serde_json::from_value(json).expect("deserialise");
    assert_eq!(back, book);
}

#[test]
fn a_book_with_no_price_list_leaves_the_field_off_the_wire() {
    let book = MenuBook::new().with(
        SalesChannel::Delivery,
        MenuCatalog::new().with(priced(177_000)),
    );
    let json = serde_json::to_value(&book).expect("serialise");
    assert!(json.get("price_lists").is_none());
}

#[test]
fn a_menu_book_without_a_fallback_field_loads() {
    // The fallback is `#[serde(default)]`, so a book that publishes only its channels still
    // applies — the same forward-compatibility the catalog and locale pack follow.
    let book: MenuBook = serde_json::from_str(r#"{"channels":[]}"#).expect("deserialise");
    assert!(
        book.is_empty(),
        "no channels and a defaulted empty fallback"
    );
}

fn translated() -> MenuEntry {
    margherita().with_name_translations(BTreeMap::from([
        ("vi".to_owned(), DisplayName::new("Bánh Margherita")),
        ("ja".to_owned(), DisplayName::new("マルゲリータ")),
    ]))
}

#[test]
fn localized_name_picks_the_locale_and_falls_back_to_the_default() {
    let entry = translated();
    assert_eq!(entry.localized_name("vi").as_str(), "Bánh Margherita");
    assert_eq!(entry.localized_name("ja").as_str(), "マルゲリータ");
    assert_eq!(
        entry.localized_name("en").as_str(),
        "Margherita",
        "a locale the item is not translated into falls back to the default name"
    );
}

#[test]
fn localizing_a_catalog_resolves_every_entry_or_keeps_its_default() {
    // The store's display language applied once: a translated item shows its localized name, an
    // untranslated one keeps its default, and the lookup by id is unchanged.
    let catalog = MenuCatalog::new().with(translated()).with(MenuEntry::new(
        item(501),
        DisplayName::new("Coke"),
        vnd(30_000),
        food_class(),
    ));
    let vietnamese = catalog.localized("vi");
    assert_eq!(
        vietnamese
            .get(item(500))
            .expect("translated item")
            .display_name
            .as_str(),
        "Bánh Margherita"
    );
    assert_eq!(
        vietnamese
            .get(item(501))
            .expect("untranslated item")
            .display_name
            .as_str(),
        "Coke",
        "an item with no translation keeps its default name"
    );
}

#[test]
fn translations_round_trip_and_an_entry_without_them_omits_the_field() {
    // The translations map is additive and `skip_serializing_if` empty, so an entry without any
    // translations serialises exactly as before (no new key) while a translated one round-trips.
    let with = MenuCatalog::new().with(translated());
    let json = serde_json::to_string(&with).expect("serialise");
    assert_eq!(
        serde_json::from_str::<MenuCatalog>(&json).expect("deserialise"),
        with
    );

    let without = serde_json::to_string(&MenuCatalog::new().with(margherita())).expect("serialise");
    assert!(
        !without.contains("display_name_translations"),
        "an entry with no translations does not carry the field on the wire"
    );
}

fn group_id(n: u128) -> ModifierGroupId {
    ModifierGroupId::new(Ulid::from_u128(n))
}

/// A "Size" group: exactly one of two, so required.
fn size_group() -> MenuModifierGroup {
    MenuModifierGroup::new(
        group_id(700),
        DisplayName::new("Size"),
        (1, 1),
        vec![item(801), item(802)],
    )
}

/// Toppings: up to two, none required.
fn toppings_group() -> MenuModifierGroup {
    MenuModifierGroup::new(
        group_id(701),
        DisplayName::new("Extra toppings"),
        (0, 2),
        vec![item(810), item(811), item(812)],
    )
}

/// Required is `min_select >= 1` and nothing else — the decision ADR-0127 makes rather than
/// carrying a second flag that could disagree with the number beside it.
#[test]
fn required_is_the_minimum_and_not_a_second_flag() {
    assert!(size_group().required(), "one of one is required");
    assert!(!toppings_group().required(), "none of two is optional");
}

/// Attachment is inverted on the way down: the entry names the groups, so the till asks once
/// per tap instead of scanning every group in the book looking for itself.
#[test]
fn an_entry_names_its_groups_and_the_catalog_resolves_them() {
    let pizza = MenuEntry::new(
        item(500),
        DisplayName::new("Margherita"),
        vnd(149_000),
        food_class(),
    )
    .with_modifier_groups(vec![group_id(700), group_id(701)]);
    let catalog = MenuCatalog::new()
        .with(pizza)
        .with_modifier_group(size_group())
        .with_modifier_group(toppings_group());

    let groups = catalog.groups_for(item(500));
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups
            .first()
            .expect("the size group")
            .display_name
            .as_str(),
        "Size"
    );
    assert_eq!(
        groups
            .get(1)
            .expect("the toppings group")
            .display_name
            .as_str(),
        "Extra toppings"
    );

    // An item nobody attached anything to asks nothing, which is most of a menu.
    assert!(catalog.groups_for(item(501)).is_empty());
}

/// A partial publish is a real state. An entry naming a group the catalog has not carried yet
/// skips that group rather than refusing the item — a till that stopped selling a pizza over a
/// late-arriving "extra cheese" would be worse than one that asks a question fewer.
#[test]
fn a_group_that_did_not_arrive_is_skipped_rather_than_refusing_the_item() {
    let pizza = MenuEntry::new(
        item(500),
        DisplayName::new("Margherita"),
        vnd(149_000),
        food_class(),
    )
    .with_modifier_groups(vec![group_id(700), group_id(999)]);
    let catalog = MenuCatalog::new()
        .with(pizza)
        .with_modifier_group(size_group());

    let groups = catalog.groups_for(item(500));
    assert_eq!(groups.len(), 1, "the one that arrived, and no refusal");
    assert_eq!(
        groups
            .first()
            .expect("the one that arrived")
            .modifier_group_id,
        group_id(700)
    );
}

/// The additive claim, checked rather than asserted in a comment: a book written before this
/// field existed still loads, and its items attach nothing.
#[test]
fn a_book_that_predates_modifier_groups_still_loads() {
    let older = r#"{"items":[{"menu_item_id":"00000000000000000000000FE4","display_name":"Margherita","unit_price":{"currency_code":"VND","amount_minor":149000},"tax_class_id":"00000000000000000000000001","available":true}]}"#;
    let catalog: MenuCatalog =
        serde_json::from_str(older).expect("a book without the field still loads");
    assert_eq!(catalog.items().len(), 1);
    assert!(catalog.modifier_groups().is_empty());
    assert!(
        catalog
            .items()
            .first()
            .expect("the one item")
            .modifier_group_ids
            .is_empty()
    );
}

/// Localizing a catalog must not empty it of anything but a name.
///
/// `localized` rebuilt the catalog with `from_items`, which carries no modifier groups — so a
/// store that published a display language served a menu with no groups on it. Every item that
/// must be asked about ("what size?", "which base?") arrived at the till attaching nothing, and
/// was sold without the question. It is a whole ADR's worth of behaviour turned off by setting a
/// locale, which is why this asserts on the groups rather than on the names.
#[test]
fn localizing_a_catalog_keeps_its_modifier_groups() {
    let pizza = translated().with_modifier_groups(vec![group_id(700)]);
    let catalog = MenuCatalog::new()
        .with(pizza)
        .with_modifier_group(size_group())
        .with_modifier_group(toppings_group());

    let vietnamese = catalog.localized("vi");
    assert_eq!(
        vietnamese.modifier_groups().len(),
        2,
        "a store that set a display language still gets every group the cloud published"
    );
    assert_eq!(
        vietnamese.groups_for(item(500)).len(),
        1,
        "and the attachment still resolves, so the till still asks the question"
    );
    assert_eq!(
        vietnamese
            .get(item(500))
            .expect("the pizza")
            .display_name
            .as_str(),
        "Bánh Margherita",
        "the name it was localized for is still resolved"
    );
}

/// The group's own name is resolved too, and by the same call — a half-localized catalog (items
/// in Vietnamese, "Size" in English) is the state that would come of carrying the groups across
/// untouched, and it is not what ADR-0074's "applied once, at the edge" means.
#[test]
fn localizing_a_catalog_resolves_its_group_names() {
    let mut size = size_group();
    size.display_name_translations
        .insert("vi".to_owned(), DisplayName::new("Cỡ"));
    let catalog = MenuCatalog::new()
        .with(margherita().with_modifier_groups(vec![group_id(700), group_id(701)]))
        .with_modifier_group(size)
        .with_modifier_group(toppings_group());

    let vietnamese = catalog.localized("vi");
    let groups = vietnamese.groups_for(item(500));
    assert_eq!(
        groups
            .first()
            .expect("the size group")
            .display_name
            .as_str(),
        "Cỡ"
    );
    assert_eq!(
        groups
            .get(1)
            .expect("the toppings group")
            .display_name
            .as_str(),
        "Extra toppings",
        "a group with no translation for the locale keeps its default name"
    );
}

fn course_id(n: u128) -> CourseId {
    CourseId::new(Ulid::from_u128(n))
}

/// "Main", third in the sequence.
fn main_course() -> MenuCourse {
    MenuCourse::new(course_id(900), DisplayName::new("Main"), 20)
}

/// The whole reason a course rides on the catalog rather than on the line: an entry names one,
/// and the catalog resolves it to a name and a position.
#[test]
fn an_entry_names_its_course_and_the_catalog_resolves_it() {
    let catalog = MenuCatalog::new()
        .with(margherita().with_course(course_id(900)))
        .with_course(main_course());

    let resolved = catalog.course_for(item(500)).expect("the pizza is a main");
    assert_eq!(resolved.display_name.as_str(), "Main");
    assert_eq!(resolved.sort, 20);
    assert_eq!(catalog.courses().len(), 1);
}

/// The forgiving posture `groups_for` takes, applied to the second entity that needs it: a
/// partial publish is a real state, and a till that dropped a pizza because its course arrived
/// late would stop selling over a word on a ticket.
#[test]
fn a_course_the_catalog_does_not_carry_resolves_to_none_rather_than_refusing() {
    let catalog = MenuCatalog::new().with(margherita().with_course(course_id(999)));
    assert_eq!(catalog.course_for(item(500)), None);
    assert_eq!(
        catalog.course_for(item(404)),
        None,
        "and an item the catalog does not carry at all is the same answer, not a different one"
    );
    assert!(
        catalog.get(item(500)).expect("still on the menu").available,
        "the item is still for sale"
    );
}

/// An item on no course is the state every store is in until somebody authors one.
#[test]
fn an_item_on_no_course_resolves_to_none_and_does_not_carry_the_field_on_the_wire() {
    let catalog = MenuCatalog::new()
        .with(margherita())
        .with_course(main_course());
    assert_eq!(catalog.course_for(item(500)), None);

    // The entry's own JSON, not the catalog's: the `MenuCourse` beside it carries a `course_id`
    // of its own, which is a different field and would make a whole-document search say nothing.
    let json = serde_json::to_string(&margherita()).expect("serialise");
    assert!(
        !json.contains("course_id"),
        "an entry on no course does not carry the field on the wire"
    );
    assert!(
        serde_json::to_string(&margherita().with_course(course_id(900)))
            .expect("serialise")
            .contains("course_id"),
        "and one on a course does"
    );
}

#[test]
fn courses_round_trip_through_json() {
    let catalog = MenuCatalog::new()
        .with(margherita().with_course(course_id(900)))
        .with_course(main_course().with_name_translations(BTreeMap::from([(
            "vi".to_owned(),
            DisplayName::new("Món chính"),
        )])));

    let json = serde_json::to_string(&catalog).expect("serialise");
    assert_eq!(
        serde_json::from_str::<MenuCatalog>(&json).expect("deserialise"),
        catalog
    );
}

/// The additive claim, checked rather than asserted in a comment: a book written before courses
/// existed still loads, and its items are on no course.
#[test]
fn a_book_that_predates_courses_still_loads() {
    let older = r#"{"items":[{"menu_item_id":"00000000000000000000000FE4","display_name":"Margherita","unit_price":{"currency_code":"VND","amount_minor":150000},"tax_class_id":"00000000000000000000000001","available":true}]}"#;
    let catalog: MenuCatalog =
        serde_json::from_str(older).expect("a book without the field still loads");
    assert_eq!(catalog.items().len(), 1);
    assert!(catalog.courses().is_empty());
    assert_eq!(catalog.course_for(item(500)), None);
}

/// Localizing must carry the courses across, and resolve their names in the same pass — the
/// mistake `from_items` already made once with the modifier groups, and would have made again.
#[test]
fn localizing_a_catalog_keeps_and_resolves_its_courses() {
    let catalog = MenuCatalog::new()
        .with(margherita().with_course(course_id(900)))
        .with_course(main_course().with_name_translations(BTreeMap::from([(
            "vi".to_owned(),
            DisplayName::new("Món chính"),
        )])))
        .with_course(MenuCourse::new(
            course_id(901),
            DisplayName::new("Dessert"),
            30,
        ));

    let vietnamese = catalog.localized("vi");
    assert_eq!(vietnamese.courses().len(), 2, "both courses come across");
    assert_eq!(
        vietnamese
            .course_for(item(500))
            .expect("the pizza")
            .display_name
            .as_str(),
        "Món chính",
    );
    assert_eq!(
        vietnamese
            .courses()
            .get(1)
            .expect("the dessert")
            .display_name
            .as_str(),
        "Dessert",
        "a course with no translation for the locale keeps its default name"
    );
}

/// A book names the menu it was compiled from, and a book from before that loads and writes
/// back unchanged (ADR-0267).
#[test]
fn a_book_names_its_menu_and_an_older_book_still_loads() {
    let menu = Ulid::from_u128(0x0190_0000_0000_0000_0000_0000_0000_0042);
    let book = MenuBook::new()
        .with(SalesChannel::DineIn, MenuCatalog::new())
        .with_menu_id(menu);
    assert_eq!(book.menu_id(), Some(menu));
    let wire = serde_json::to_value(&book).expect("serialise");
    assert_eq!(
        wire.get("menu_id"),
        Some(&serde_json::json!(menu.to_string()))
    );
    let back: MenuBook = serde_json::from_value(wire).expect("deserialise");
    assert_eq!(back, book);

    let older = serde_json::json!({ "channels": [], "fallback": { "items": [] } });
    let loaded: MenuBook = serde_json::from_value(older).expect("an older book loads");
    assert_eq!(loaded.menu_id(), None);
    let rewritten = serde_json::to_value(&loaded).expect("serialise");
    assert!(
        rewritten.get("menu_id").is_none(),
        "absent stays absent: {rewritten}"
    );
}

/// ADR-0291's fields round-trip, and a book written before them loads with their defaults.
#[test]
fn option_links_round_trip_and_an_older_book_loads_with_defaults() {
    use crate::menu::{GroupPricingMode, MenuModifierAssignment, MenuOption};
    use crate::wire_enum::Open;

    let mut group = size_group();
    group.options = vec![MenuOption {
        menu_item_id: item(802),
        price: Money::new(CurrencyCode::VND, 50_000),
        preselected: true,
        max_quantity: 2,
    }];
    group.pricing_mode = Open::from_known(GroupPricingMode::Max);
    group.split = true;
    let mut entry = MenuEntry::new(
        item(800),
        DisplayName::new("Half and half"),
        Money::new(CurrencyCode::VND, 0),
        TaxClassId::new(Ulid::from_u128(1)),
    );
    entry.standalone = false;
    entry.modifier_assignments = vec![MenuModifierAssignment {
        modifier_group_id: group_id(700),
        min_select: 2,
        max_select: 2,
        option_overrides: Vec::new(),
        allocation_weights: Vec::new(),
    }];
    let catalog = MenuCatalog::new().with(entry).with_modifier_group(group);
    let json = serde_json::to_string(&catalog).expect("serialise");
    let back: MenuCatalog = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, catalog);
    assert!(json.contains("\"pricing_mode\":\"GROUP_PRICING_MODE_MAX\""));

    let older = r#"{"items":[{"menu_item_id":"01J00000000000000000000001","display_name":"Old",
        "unit_price":{"currency_code":"VND","amount_minor":1},"tax_class_id":"01J00000000000000000000002"}],
        "modifier_groups":[{"modifier_group_id":"01J00000000000000000000003","display_name":"Size",
        "min_select":0,"max_select":1,"member_menu_item_ids":[]}]}"#;
    let loaded: MenuCatalog = serde_json::from_str(older).expect("an older book loads");
    let entry = loaded.items().first().expect("the entry");
    assert!(entry.standalone && entry.modifier_assignments.is_empty());
    let group = loaded.modifier_groups().first().expect("the group");
    assert!(group.options.is_empty() && !group.split && !group.kitchen_only);
    assert_eq!(group.pricing_mode.known(), GroupPricingMode::Unspecified);
}

#[test]
fn an_entrys_sale_windows_round_trip_and_are_absent_while_empty() {
    use crate::campaign::PublishedSchedule;
    let plain = serde_json::to_value(margherita()).expect("serialise");
    assert!(
        plain.get("availability").is_none(),
        "an entry with no windows keeps its bytes"
    );
    let mut lunch = margherita();
    lunch.availability = vec![PublishedSchedule {
        days: 0b001_1111,
        start_minute: 11 * 60,
        end_minute: 14 * 60,
    }];
    let text = serde_json::to_string(&lunch).expect("serialise");
    let back: MenuEntry = serde_json::from_str(&text).expect("deserialise");
    assert_eq!(back, lunch);
    // A document from before the field reads as always available.
    let older: MenuEntry = serde_json::from_value(plain).expect("deserialise");
    assert!(older.availability.is_empty());
}
