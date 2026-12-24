// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A combo line records each component's share by standalone price, the tax mode applied and what
//! the bill taxes, and the bill taxes each part at its class
//! ([ADR-0295](../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
//!
//! The owner's combo: Pizza A (food, 8 %, 100,000 alone) and a Coca (drinks, 10 %, 50,000 alone)
//! sold together at 75,000, so the pizza's share is 50,000 and the Coca's 25,000.

use std::num::NonZeroU32;
use std::sync::Arc;

use pos_core::decision::Actor;
use pos_core::menu::{RequestedChoice, RequestedLine, expand_choices, reprice_line};
use pos_edge::AppError;
use pos_edge::app::IntakeIntent;
use pos_edge::{Edge, EdgeSession, InMemoryReceipts, LineDraft, StoreIdentity};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::SalesChannel;
use pos_proto::ids::ReasonCodeId;
use pos_proto::ids::{
    DeviceId, EmployeeId, MenuItemId, ModifierGroupId, StoreId, TableId, TaxClassId,
};
use pos_proto::locale::{ComboComponentVoid, ComboTaxMode, TaxRate, TaxRateTable};
use pos_proto::menu::{
    ItemKind, MenuAllocationWeight, MenuCatalog, MenuEntry, MenuModifierAssignment,
    MenuModifierGroup, MenuOption,
};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::reason_codes::{PublishedReasonCodes, ReasonAction};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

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

fn food() -> TaxClassId {
    EdgeSession::standard_tax_class()
}

fn drinks() -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(77))
}

/// The slot `n` offering `option` free, weighing it at `weight`.
fn slot(
    n: u128,
    name: &str,
    option: u128,
    weight: i64,
) -> (MenuModifierGroup, MenuModifierAssignment) {
    let mut group_row =
        MenuModifierGroup::new(group(n), DisplayName::new(name), (1, 1), vec![item(option)]);
    group_row.options = vec![MenuOption {
        menu_item_id: item(option),
        price: vnd(0),
        preselected: false,
        max_quantity: 1,
    }];
    let assignment = MenuModifierAssignment {
        modifier_group_id: group(n),
        min_select: 1,
        max_select: 1,
        option_overrides: Vec::new(),
        allocation_weights: vec![MenuAllocationWeight {
            menu_item_id: item(option),
            allocation_weight: vnd(weight),
        }],
    };
    (group_row, assignment)
}

fn session(own_mode: ComboTaxMode) -> EdgeSession {
    weighed_session(own_mode, 100_000, 50_000)
}

/// [`session`], with the slots weighing the pizza at `main` and the Coca at `drink`.
fn weighed_session(own_mode: ComboTaxMode, main: i64, drink: i64) -> EdgeSession {
    let (main, main_slot) = slot(910, "Main", 500, main);
    let (drink, drink_slot) = slot(911, "Drink", 701, drink);
    let mut combo = MenuEntry::new(
        item(800),
        DisplayName::new("Combo A"),
        vnd(75_000),
        drinks(),
    )
    .with_modifier_groups(vec![group(910), group(911)]);
    combo.kind = Open::from_known(ItemKind::Combo);
    combo.combo_tax_mode = Open::from_known(own_mode);
    combo.modifier_assignments = vec![main_slot, drink_slot];
    let menu = MenuCatalog::new()
        .with(combo)
        .with(MenuEntry::new(
            item(500),
            DisplayName::new("Pizza A"),
            vnd(100_000),
            food(),
        ))
        .with(MenuEntry::new(
            item(701),
            DisplayName::new("Coca"),
            vnd(50_000),
            drinks(),
        ))
        .with_modifier_group(main)
        .with_modifier_group(drink);
    let rates = TaxRateTable::new()
        .with(food(), SalesChannel::DineIn, TaxRate::from_percent(8))
        .with(drinks(), SalesChannel::DineIn, TaxRate::from_percent(10));
    EdgeSession::bootstrap()
        .with_menu(menu)
        .with_tax_rates(rates)
}

fn edge_over(store: FakeStore, own_mode: ComboTaxMode) -> Edge<FakeStore> {
    Edge::new(
        store,
        StoreIdentity::for_store(store_id()),
        session(own_mode),
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

fn a_combo() -> LineDraft {
    LineDraft {
        menu_item_id: item(800),
        display_name: DisplayName::new("Combo A"),
        quantity: Quantity::ONE,
        unit_price: vnd(1),
        line_total: vnd(1),
        tax_class_id: drinks(),
        tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
        seat: None,
        course_id: None,
        modifier_menu_item_ids: Vec::new(),
        note_present: false,
    }
}

fn choices() -> [RequestedChoice; 2] {
    [500, 701].map(|n| RequestedChoice {
        menu_item_id: item(n),
        quantity: 1,
        parent_index: None,
    })
}

async fn line_logged(store: &FakeStore) -> serde_json::Value {
    let query = EventQuery::first(store_id(), NonZeroU32::new(256).expect("non-zero"));
    store
        .read(&query)
        .await
        .expect("read the log")
        .iter()
        .find(|envelope| envelope.event_type.as_str() == "sales.order_line.added")
        .map(|envelope| serde_json::from_str(envelope.data.as_json()).expect("json"))
        .expect("the line")
}

#[test]
fn a_combo_records_its_shares_and_the_bill_taxes_each_at_its_class() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone(), ComboTaxMode::Unspecified);
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");
        edge.add_chosen_line(server(), table(), a_combo(), &choices(), None)
            .await
            .expect("a combo with a pizza and a Coca is sold");

        let line = line_logged(&store).await;
        assert_eq!(line["line_total"]["amount_minor"], 75_000);
        assert_eq!(
            line["combo_tax_mode"],
            "COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE"
        );
        let shares = &line["component_shares"];
        assert_eq!(shares[0]["menu_item_id"], item(500).to_string());
        assert_eq!(shares[0]["allocated_amount"]["amount_minor"], 50_000);
        assert_eq!(shares[1]["allocated_amount"]["amount_minor"], 25_000);
        assert_eq!(line["tax_parts"][0]["tax_class_id"], food().to_string());
        assert_eq!(line["tax_parts"][1]["tax_class_id"], drinks().to_string());

        let bill = edge.open_bill(server(), table()).await.expect("a bill");
        let totals = edge.bill_totals(bill.bill_id).expect("totals");
        let bases: Vec<_> = totals
            .tax_lines
            .iter()
            .map(|line| {
                (
                    line.tax_class_id,
                    line.taxable_base.amount_minor,
                    line.rate_basis_points,
                )
            })
            .collect();
        assert!(bases.contains(&(food(), 50_000, 800)), "{bases:?}");
        assert!(bases.contains(&(drinks(), 25_000, 1_000)), "{bases:?}");
        assert_eq!(totals.subtotal, vnd(75_000));
    });
}

#[test]
fn the_live_read_carries_each_dish_and_its_share_in_the_order_a_void_counts() {
    run_ready(async {
        let edge = edge_over(FakeStore::default(), ComboTaxMode::Unspecified);
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");
        edge.add_chosen_line(server(), table(), a_combo(), &choices(), None)
            .await
            .expect("sold");
        let orders = edge.live_orders();
        let combo = orders
            .first()
            .and_then(|order| order.lines.first())
            .expect("the line");
        let shares: Vec<_> = combo
            .component_shares
            .iter()
            .map(|share| (share.menu_item_id, share.allocated_amount.amount_minor))
            .collect();
        assert_eq!(shares, vec![(item(500), 50_000), (item(701), 25_000)]);
        assert_eq!(
            combo.menu_item_id,
            item(800),
            "a reloaded till knows the line's item"
        );
    });
}

#[test]
fn a_combo_taxed_at_its_own_rate_is_one_part_and_still_records_its_shares() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone(), ComboTaxMode::ComboItemRate);
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");
        edge.add_chosen_line(server(), table(), a_combo(), &choices(), None)
            .await
            .expect("sold");
        let line = line_logged(&store).await;
        assert_eq!(line["combo_tax_mode"], "COMBO_TAX_MODE_COMBO_ITEM_RATE");
        assert_eq!(line["component_shares"].as_array().map(Vec::len), Some(2));
        assert_eq!(line["tax_parts"].as_array().map(Vec::len), Some(1));
        assert_eq!(line["tax_parts"][0]["tax_class_id"], drinks().to_string());

        let bill = edge.open_bill(server(), table()).await.expect("a bill");
        let totals = edge.bill_totals(bill.bill_id).expect("totals");
        assert_eq!(totals.tax_lines.len(), 1);
    });
}

/// The owner's combo with `rule` as its own component-void rule.
fn edge_voiding(store: FakeStore, rule: ComboComponentVoid) -> Edge<FakeStore> {
    let mut session = session(ComboTaxMode::Unspecified);
    let mut menu = session.menu.clone();
    let combo = menu.get(item(800)).cloned().expect("the combo");
    let mut own = combo;
    own.combo_component_void = Open::from_known(rule);
    menu = MenuCatalog::new()
        .with(own)
        .with(menu.get(item(500)).cloned().expect("pizza"))
        .with(menu.get(item(701)).cloned().expect("coca"))
        .with_modifier_group(menu.modifier_groups()[0].clone())
        .with_modifier_group(menu.modifier_groups()[1].clone());
    session = session.with_menu(menu);
    Edge::new(
        store,
        StoreIdentity::for_store(store_id()),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

fn void_reason() -> ReasonCodeId {
    PublishedReasonCodes::framework_default()
        .for_action(ReasonAction::VoidLine)
        .next()
        .expect("a framework void reason")
        .id
}

#[test]
fn a_component_is_refused_by_default_and_repriced_off_where_the_combo_says() {
    run_ready(async {
        let refusing = edge_voiding(FakeStore::default(), ComboComponentVoid::Unspecified);
        refusing
            .seat_table(server(), table(), None)
            .await
            .expect("seats");
        let refused_line = refusing
            .add_chosen_line(server(), table(), a_combo(), &choices(), None)
            .await
            .expect("sold");
        let refused = refusing
            .void_combo_component(server(), refused_line.order_line_id, 1, void_reason(), None)
            .await;
        assert!(
            matches!(refused, Err(AppError::ComponentVoidRefused)),
            "{refused:?}"
        );

        let store = FakeStore::default();
        let edge = edge_voiding(store.clone(), ComboComponentVoid::RepriceWithoutComponent);
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");
        let line = edge
            .add_chosen_line(server(), table(), a_combo(), &choices(), None)
            .await
            .expect("sold");
        edge.void_combo_component(server(), line.order_line_id, 1, void_reason(), None)
            .await
            .expect("the Coca comes off");

        let query = EventQuery::first(store_id(), NonZeroU32::new(256).expect("non-zero"));
        let logged = store.read(&query).await.expect("read");
        let voided: serde_json::Value = logged
            .iter()
            .find(|envelope| envelope.event_type.as_str() == "sales.order_line.component_voided")
            .map(|envelope| serde_json::from_str(envelope.data.as_json()).expect("json"))
            .expect("the component void");
        assert_eq!(voided["menu_item_id"], item(701).to_string());
        assert_eq!(voided["amount_delta"]["amount_minor"], -25_000);

        let bill = edge.open_bill(server(), table()).await.expect("a bill");
        // A rebuilt edge folds the same line and bill from the log.
        let rebuilt = edge_voiding(store.clone(), ComboComponentVoid::RepriceWithoutComponent);
        rebuilt.rebuild().await.expect("rebuild");
        for edge in [&edge, &rebuilt] {
            let orders = edge.live_orders();
            let combo = orders
                .first()
                .and_then(|order| order.lines.first())
                .expect("the line");
            assert_eq!(
                combo.modifier_choices.len(),
                1,
                "the Coca is not made or printed"
            );
            // The screens read the dish left, with its share, at the index a next void sends.
            let shares: Vec<_> = combo
                .component_shares
                .iter()
                .map(|share| (share.menu_item_id, share.allocated_amount.amount_minor))
                .collect();
            assert_eq!(shares, vec![(item(500), 50_000)]);
            let totals = edge.bill_totals(bill.bill_id).expect("totals");
            assert_eq!(totals.subtotal, vnd(50_000));
            let bases: Vec<_> = totals
                .tax_lines
                .iter()
                .map(|line| (line.tax_class_id, line.taxable_base.amount_minor))
                .collect();
            assert_eq!(bases, vec![(food(), 50_000)]);
        }
    });
}

#[test]
fn voiding_the_last_component_voids_the_line() {
    run_ready(async {
        let edge = edge_voiding(
            FakeStore::default(),
            ComboComponentVoid::RepriceWithoutComponent,
        );
        edge.seat_table(server(), table(), None)
            .await
            .expect("seats");
        let line = edge
            .add_chosen_line(server(), table(), a_combo(), &choices(), None)
            .await
            .expect("sold");
        edge.void_combo_component(server(), line.order_line_id, 0, void_reason(), None)
            .await
            .expect("the pizza comes off");
        let last = edge
            .void_combo_component(server(), line.order_line_id, 0, void_reason(), None)
            .await
            .expect("the Coca comes off");
        assert_eq!(last.state, pos_proto::OrderLineState::Voided);
    });
}

/// A config pull that lands between pricing an inbound order and opening it must not split its
/// combo by the new weights: the shares are the price's, from the snapshot that priced it
/// (ADR-0302 decision 4). Before the fix the split was read from the live session, and this
/// recorded 25,000 / 50,000.
#[test]
fn an_inbound_combo_splits_on_the_snapshot_that_priced_it() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone(), ComboTaxMode::Unspecified);
        let priced_on = edge.session();
        let choices = choices();
        let requested = RequestedLine {
            menu_item_id: item(800),
            quantity: Quantity::ONE,
            modifier_menu_item_ids: expand_choices(&choices).expect("choices expand"),
            quoted_unit_price: None,
            typed_unit_price: None,
            weight_source: None,
            modifier_choices: choices.to_vec(),
        };
        let priced = reprice_line(
            &priced_on.menu,
            &priced_on.tax_rates,
            SalesChannel::DineIn,
            &requested,
        )
        .expect("the combo prices");
        // The config-pull loop swaps the session before the order is opened.
        edge.apply_session(weighed_session(ComboTaxMode::Unspecified, 50_000, 100_000));
        let intent = IntakeIntent {
            sales_channel: "SALES_CHANNEL_DINE_IN",
            external_reference: "combo-1",
            total: priced.line_total,
            repriced: false,
            vendor_id: None,
            subject_id: None,
            recipient: None,
            price_list_code: None,
            priced_on: Some(&priced_on),
        };
        edge.open_inbound_order(
            server().device_id,
            Open::from_known(SalesChannel::DineIn),
            None,
            &[(priced, None)],
            Some(intent),
        )
        .await
        .expect("the order opens");

        let line = line_logged(&store).await;
        let shares = &line["component_shares"];
        assert_eq!(shares[0]["allocated_amount"]["amount_minor"], 50_000);
        assert_eq!(shares[1]["allocated_amount"]["amount_minor"], 25_000);
    });
}
