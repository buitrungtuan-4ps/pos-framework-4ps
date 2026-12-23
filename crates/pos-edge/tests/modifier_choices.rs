// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A line's options as a tree
//! ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 10): a set lunch's drink, and the drink's own "ice" choice under it.
//!
//! The edge holds every item and option to its own groups, prices the tree, and records it on
//! `sales.order_line.added` beside the flat list an older reader still fires and prints from. A
//! device that sends only the flat list is recorded exactly as before, with no `modifier_choices`.

use std::num::NonZeroU32;
use std::sync::Arc;

use pos_core::decision::Actor;
use pos_core::menu::RequestedChoice;
use pos_edge::{AppError, Edge, EdgeSession, InMemoryReceipts, LineDraft, StoreIdentity};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::SalesChannel;
use pos_proto::ids::{
    DeviceId, EmployeeId, MenuItemId, ModifierGroupId, StoreId, TableId, TaxClassId,
};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry, MenuModifierGroup, MenuOption};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

fn server() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(1))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn item(n: u128) -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(n))
}

fn group(n: u128) -> ModifierGroupId {
    ModifierGroupId::new(Ulid::from_u128(n))
}

fn table() -> TableId {
    TableId::new(Ulid::from_u128(42))
}

fn class() -> TaxClassId {
    EdgeSession::standard_tax_class()
}

fn option(n: u128, minor: i64) -> MenuOption {
    MenuOption {
        menu_item_id: item(n),
        price: vnd(minor),
        preselected: false,
        max_quantity: 1,
    }
}

/// A 200,000₫ set lunch (900) with a required drink (710): a cola (901) at no charge or a juice
/// (902) at 15,000₫. The cola has its own required ice choice (711): no ice (903) or less ice (904).
fn session() -> EdgeSession {
    let entry = |id: u128, name: &str, price: i64| {
        MenuEntry::new(item(id), DisplayName::new(name), vnd(price), class())
    };
    let mut drink = MenuModifierGroup::new(
        group(710),
        DisplayName::new("Drink"),
        (1, 1),
        vec![item(901), item(902)],
    );
    drink.options = vec![option(901, 0), option(902, 15_000)];
    let ice = MenuModifierGroup::new(
        group(711),
        DisplayName::new("Ice"),
        (1, 1),
        vec![item(903), item(904)],
    );
    let menu = MenuCatalog::new()
        .with(entry(900, "Set lunch", 200_000).with_modifier_groups(vec![group(710)]))
        .with(entry(901, "Cola", 30_000).with_modifier_groups(vec![group(711)]))
        .with(entry(902, "Juice", 45_000))
        .with(entry(903, "No ice", 0))
        .with(entry(904, "Less ice", 0))
        .with_modifier_group(drink)
        .with_modifier_group(ice);
    let rates = TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(8));
    EdgeSession::bootstrap()
        .with_menu(menu)
        .with_tax_rates(rates)
}

fn edge_over(store: FakeStore) -> Edge<FakeStore> {
    Edge::new(
        store,
        StoreIdentity::for_store(store_id()),
        session(),
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

/// A set lunch as a device sends it; the edge replaces the amounts with its own.
fn a_set(modifiers: Vec<MenuItemId>) -> LineDraft {
    LineDraft {
        menu_item_id: item(900),
        display_name: DisplayName::new("Set lunch"),
        quantity: Quantity::ONE,
        unit_price: vnd(1),
        line_total: vnd(1),
        tax_class_id: class(),
        tax_rate: Ratio::basis_points(800).expect("a valid rate"),
        seat: None,
        course_id: None,
        modifier_menu_item_ids: modifiers,
        note_present: false,
    }
}

fn choice(n: u128, parent_index: Option<u16>) -> RequestedChoice {
    RequestedChoice {
        menu_item_id: item(n),
        quantity: 1,
        parent_index,
    }
}

/// The payload of every `sales.order_line.added` in the log, as JSON.
async fn lines_logged(store: &FakeStore) -> Vec<serde_json::Value> {
    let query = EventQuery::first(store_id(), NonZeroU32::new(256).expect("non-zero"));
    store
        .read(&query)
        .await
        .expect("read the log")
        .iter()
        .filter(|envelope| envelope.event_type.as_str() == "sales.order_line.added")
        .map(|envelope| serde_json::from_str(envelope.data.as_json()).expect("json"))
        .collect()
}

#[test]
fn a_drink_and_its_ice_are_recorded_as_a_tree_beside_the_flat_list() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone());
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");

        let choices = [choice(901, None), choice(903, Some(0))];
        edge.add_chosen_line(server(), table(), a_set(Vec::new()), &choices, None)
            .await
            .expect("a set with a cola and no ice is sold");

        let logged = lines_logged(&store).await;
        let line = logged.first().expect("one line");
        assert_eq!(
            line["unit_price"]["amount_minor"], 200_000,
            "the cola is free in the set"
        );
        assert_eq!(
            line["modifier_menu_item_ids"],
            serde_json::json!([item(901).to_string(), item(903).to_string()])
        );
        assert_eq!(
            line["modifier_display_names"],
            serde_json::json!(["Cola", "No ice"])
        );
        let recorded = &line["modifier_choices"];
        assert_eq!(recorded[0]["modifier_group_id"], group(710).to_string());
        assert_eq!(recorded[0]["unit_price"]["amount_minor"], 0);
        assert!(recorded[0].get("parent_index").is_none());
        assert_eq!(recorded[1]["modifier_group_id"], group(711).to_string());
        assert_eq!(recorded[1]["parent_index"], 0);
        assert_eq!(recorded[1]["display_name"], "No ice");

        // A screen that rebuilds from the live read gets the same tree, so a kitchen board can
        // indent the ice under the cola.
        let rebuilt = edge.live_orders();
        let line = rebuilt
            .first()
            .and_then(|order| order.lines.first())
            .expect("the line is live");
        let tree: Vec<_> = line
            .modifier_choices
            .iter()
            .map(|choice| (choice.menu_item_id, choice.parent_index))
            .collect();
        assert_eq!(tree, [(item(901), None), (item(903), Some(0))]);
    });
}

#[test]
fn a_drink_without_its_required_ice_is_refused() {
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");

        let refused = edge
            .add_chosen_line(
                server(),
                table(),
                a_set(Vec::new()),
                &[choice(901, None)],
                None,
            )
            .await;
        assert!(
            matches!(refused, Err(AppError::ModifierSelectionInvalid)),
            "the cola's own required group holds, got {refused:?}"
        );
    });
}

#[test]
fn a_flat_list_that_disagrees_with_the_choices_is_refused_and_one_that_agrees_is_kept() {
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");
        let choices = [choice(901, None), choice(904, Some(0))];

        let refused = edge
            .add_chosen_line(server(), table(), a_set(vec![item(902)]), &choices, None)
            .await;
        assert!(matches!(refused, Err(AppError::ModifierSelectionInvalid)));

        // A newer device sends both, so that an older edge still reads the flat list.
        edge.add_chosen_line(
            server(),
            table(),
            a_set(vec![item(904), item(901)]),
            &choices,
            None,
        )
        .await
        .expect("the same items in another order agree");
    });
}

#[test]
fn a_device_that_sends_only_the_flat_list_is_recorded_as_before() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone());
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");

        edge.add_line(server(), table(), a_set(vec![item(902)]))
            .await
            .expect("a set with a juice is sold");

        let logged = lines_logged(&store).await;
        let line = logged.first().expect("one line");
        assert_eq!(line["unit_price"]["amount_minor"], 215_000);
        assert!(
            line.get("modifier_choices").is_none(),
            "no choices, no key: the bytes every line had before"
        );
    });
}
