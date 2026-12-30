// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the counter may take and offer: tender, tip and split keys, channels, walk-ins, fees and reasons.

use pos_proto::SalesChannel;
use pos_proto::ids::MenuItemId;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

use super::super::session_from_config;
use super::item;
use crate::app::EdgeSession;

#[test]
fn an_inventory_document_rebuilds_the_recipe_book_and_drives_auto_86() {
    use pos_core::inventory::StockProjection;
    use pos_proto::enums::UnitOfMeasure;
    use pos_proto::ids::IngredientId;
    use pos_proto::inventory::{
        PublishedIngredient, PublishedInventory, PublishedRecipe, PublishedRecipeLine,
    };
    use pos_proto::quantity::Quantity;
    use pos_proto::wire_enum::Open;

    let dough = IngredientId::new(Ulid::from_u128(0xD0));
    // One item needs 100 g of dough per unit, and is 86'd at or below 2 makeable.
    let node = PublishedInventory::from_parts(
        vec![PublishedIngredient {
            id: dough,
            name: DisplayName::new("Dough"),
            unit: Open::from_known(UnitOfMeasure::Gram),
        }],
        vec![PublishedRecipe {
            item: item(),
            lines: vec![PublishedRecipeLine {
                ingredient: dough,
                per_unit: Quantity::from_milli(100_000),
            }],
            auto_86_threshold: 2,
        }],
        Vec::new(),
    );
    let document =
        serde_json::json!({ "inventory": serde_json::to_value(&node).expect("inventory") });

    let rebuilt = session_from_config(&EdgeSession::bootstrap(), &document);
    assert_eq!(rebuilt.recipe_thresholds.get(&item()).copied(), Some(2));

    // The delivered recipe is a real runtime `RecipeBook`: against a stock projection, the auto-86
    // decision follows §8 — 250 g makes 2 (not strictly above the threshold of 2, so 86'd), 350 g
    // makes 3 (above it, so sellable). This proves the wire→session→availability path.
    let mut low = StockProjection::new();
    low.set_on_hand(dough, Quantity::from_milli(250_000));
    assert!(
        !rebuilt.item_sellable(item(), &low),
        "2 makeable is not strictly above the threshold of 2"
    );
    let mut high = StockProjection::new();
    high.set_on_hand(dough, Quantity::from_milli(350_000));
    assert!(
        rebuilt.item_sellable(item(), &high),
        "3 makeable is above the threshold, so sellable"
    );

    // An item with no recipe is always sellable, whatever the stock.
    let untracked = MenuItemId::new(Ulid::from_u128(0x999));
    assert!(rebuilt.item_sellable(untracked, &StockProjection::new()));

    // No `inventory` node: the base book stays empty (a bad publish never blanks recipes).
    let no_node = session_from_config(&EdgeSession::bootstrap(), &serde_json::json!({ "x": 1 }));
    assert!(no_node.recipe_thresholds.is_empty());
}

#[test]
fn channels_and_tender_nodes_gate_the_session_and_absent_means_no_restriction() {
    use pos_proto::{PaymentMethod, SalesChannel};

    // A store with no nodes published has no restriction — every channel and tender is accepted.
    let base = EdgeSession::bootstrap();
    assert!(base.channel_enabled(SalesChannel::Delivery));
    assert!(base.tender_accepted(PaymentMethod::Card));

    // Publishing `channels` = [DINE_IN] and `tender` = [CASH] makes each authoritative.
    let document = serde_json::json!({
        "channels": { "enabled": ["SALES_CHANNEL_DINE_IN"] },
        "tender": { "accepted": ["PAYMENT_METHOD_CASH"] },
    });
    let rebuilt = session_from_config(&base, &document);
    assert!(rebuilt.channel_enabled(SalesChannel::DineIn));
    assert!(
        !rebuilt.channel_enabled(SalesChannel::Delivery),
        "a channel not listed is refused once a node is published"
    );
    assert!(rebuilt.tender_accepted(PaymentMethod::Cash));
    assert!(
        !rebuilt.tender_accepted(PaymentMethod::Card),
        "a method not listed is refused once a node is published"
    );

    // A publish that carries neither node leaves the prior restriction untouched (never-blank).
    let unchanged = session_from_config(&rebuilt, &serde_json::json!({ "other": true }));
    assert!(!unchanged.channel_enabled(SalesChannel::Delivery));
    assert!(!unchanged.tender_accepted(PaymentMethod::Card));
}

/// The tip keys are what the `tender_keys` node sets: the defaults where it sets nothing or the
/// node is gone, each key as set, once, a key at `0` left out, and a value out of range or
/// unreadable read as its default. A node that is not an object keeps the keys the store had.
#[test]
fn the_tip_keys_are_what_the_tender_keys_node_sets_and_today_s_keys_otherwise() {
    let keys = |base: &EdgeSession, node: serde_json::Value| {
        session_from_config(base, &serde_json::json!({ "tender_keys": node }))
            .tender_keys
            .tip_percents()
    };
    let base = EdgeSession::bootstrap();
    assert_eq!(base.tender_keys.tip_percents(), vec![5, 10, 15]);
    assert_eq!(keys(&base, serde_json::json!({})), vec![5, 10, 15]);

    let set = serde_json::json!({
        "first_tip_percent": 10, "second_tip_percent": 0, "third_tip_percent": 20,
    });
    let store = session_from_config(&base, &serde_json::json!({ "tender_keys": set }));
    assert_eq!(store.tender_keys.tip_percents(), vec![10, 20]);
    assert_eq!(
        keys(
            &base,
            serde_json::json!({
                "first_tip_percent": 10, "second_tip_percent": 10, "third_tip_percent": 15,
            })
        ),
        vec![10, 15],
        "a percentage an earlier key offers is offered once"
    );
    assert_eq!(
        keys(
            &base,
            serde_json::json!({
                "first_tip_percent": 0, "second_tip_percent": 0, "third_tip_percent": 0,
            })
        ),
        Vec::<u8>::new(),
        "every key hidden"
    );
    assert_eq!(
        keys(
            &base,
            serde_json::json!({
                "first_tip_percent": 101, "second_tip_percent": "ten", "third_tip_percent": -5,
            })
        ),
        vec![5, 10, 15],
        "out of range or unreadable reads as the default"
    );

    assert_eq!(
        session_from_config(&store, &serde_json::json!({}))
            .tender_keys
            .tip_percents(),
        vec![5, 10, 15],
        "a document with no tender_keys node carries no setting"
    );
    assert_eq!(
        keys(&store, serde_json::json!("not a node")),
        vec![10, 20],
        "a node that cannot be read keeps the keys the store had"
    );
    assert_eq!(
        store.accepted_tender, None,
        "the keys say nothing about the tender a store takes"
    );
}

/// The most ways an even split offers is what the `tender_keys` node sets, from 2 to 12, and six
/// where it sets none, sets one outside that, or sets one nobody can read.
#[test]
fn the_split_ways_are_what_the_tender_keys_node_sets_and_six_otherwise() {
    let ways = |node: serde_json::Value| {
        session_from_config(
            &EdgeSession::bootstrap(),
            &serde_json::json!({ "tender_keys": node }),
        )
        .tender_keys
        .split_ways_max()
    };
    assert_eq!(EdgeSession::bootstrap().tender_keys.split_ways_max(), 6);
    assert_eq!(ways(serde_json::json!({ "split_ways_max": 8 })), 8);
    assert_eq!(ways(serde_json::json!({ "split_ways_max": 12 })), 12);
    for unread in [
        serde_json::json!({}),
        serde_json::json!({ "split_ways_max": 1 }),
        serde_json::json!({ "split_ways_max": 13 }),
        serde_json::json!({ "split_ways_max": "8" }),
    ] {
        assert_eq!(ways(unread.clone()), 6, "{unread}");
    }
}

/// A walk-in opens on the channel the `counter` node sets: takeaway where it sets none, sets one
/// nobody can read, or is gone, and the channel it had where the node is not an object.
#[test]
fn a_walk_in_opens_on_the_channel_the_counter_node_sets_and_takeaway_otherwise() {
    let opens_on = |base: &EdgeSession, node: serde_json::Value| {
        session_from_config(base, &serde_json::json!({ "counter": node }))
            .counter
            .walk_in_channel()
            .sales_channel()
    };
    let base = EdgeSession::bootstrap();
    assert_eq!(
        base.counter.walk_in_channel().sales_channel(),
        SalesChannel::Takeaway
    );
    let eats_in = session_from_config(
        &base,
        &serde_json::json!({ "counter": { "walk_in_channel": "WALK_IN_CHANNEL_DINE_IN" } }),
    );
    assert_eq!(
        eats_in.counter.walk_in_channel().sales_channel(),
        SalesChannel::DineIn
    );
    for unread in [
        serde_json::json!({}),
        serde_json::json!({ "walk_in_channel": "WALK_IN_CHANNEL_DRIVE_THROUGH" }),
        serde_json::json!({ "walk_in_channel": 2 }),
    ] {
        assert_eq!(
            opens_on(&eats_in, unread.clone()),
            SalesChannel::Takeaway,
            "{unread}"
        );
    }
    assert_eq!(
        session_from_config(&eats_in, &serde_json::json!({}))
            .counter
            .walk_in_channel()
            .sales_channel(),
        SalesChannel::Takeaway,
        "a document with no counter node carries no setting"
    );
    assert_eq!(
        opens_on(&eats_in, serde_json::json!("not a node")),
        SalesChannel::DineIn,
        "a node that cannot be read keeps the channel the store had"
    );
    assert_eq!(
        eats_in.enabled_channels, None,
        "the walk-in channel says nothing about the channels a store accepts"
    );
}

#[test]
fn an_absent_or_malformed_floor_or_stations_node_leaves_the_plans_unchanged() {
    use pos_proto::floor::{FloorArea, FloorPlan, FloorTable};
    use pos_proto::ids::{AreaId, TableId};

    let table_id = TableId::new(Ulid::from_u128(0xA2));
    let base = EdgeSession::bootstrap().with_floor(FloorPlan::new().with(FloorArea::top(
        AreaId::new(Ulid::from_u128(2)),
        DisplayName::new("Main"),
        vec![FloorTable {
            table_id,
            label: DisplayName::new("M1"),
            seats: 2,
            position: None,
        }],
    )));

    // No floor/stations node: the seeded floor survives.
    let no_node = session_from_config(&base, &serde_json::json!({ "other": true }));
    assert!(no_node.floor.table(table_id).is_some());

    // A malformed node is ignored, not fatal, and does not blank the plan.
    let malformed = session_from_config(
        &base,
        &serde_json::json!({ "floor": "nope", "stations": 5 }),
    );
    assert!(
        malformed.floor.table(table_id).is_some(),
        "a malformed floor node leaves the plan unchanged"
    );
}

/// A published reason list replaces the framework default wholesale, and an absent one leaves it.
///
/// The replace rule is ADR-0115's, and it is the point of the node: an operator who judges
/// "customer changed their mind" wrong for their business removes it, and a merge would put it
/// straight back. The other half matters just as much — a store that has never published a list
/// must still be able to void a mis-keyed line during a cloud outage on its first day (ADR-0001),
/// so an absent node leaves the framework set standing rather than blanking the pickers.
#[test]
fn a_published_reason_list_replaces_the_framework_set_and_an_absent_one_leaves_it() {
    use pos_proto::ids::ReasonCodeId;
    use pos_proto::reason_codes::{
        PublishedReasonCode, PublishedReasonCodes, ReasonAction, ReasonCode,
    };

    let base = EdgeSession::bootstrap();
    assert!(
        base.reason_codes.codes().len() > 1,
        "the bootstrap ships the framework set, so a store can void before it ever syncs"
    );

    // One authored entry, valid only for voiding a line.
    let authored = PublishedReasonCodes::from_parts(vec![PublishedReasonCode::new(
        ReasonCodeId::new(Ulid::from_u128(9_000)),
        ReasonCode::new("KEYED_WRONG"),
        DisplayName::new("Keyed in error"),
        vec![ReasonAction::VoidLine],
    )]);
    let document = serde_json::json!({
        "reason_codes": serde_json::to_value(&authored).expect("serialize"),
    });

    let rebuilt = session_from_config(&base, &document);
    assert_eq!(
        rebuilt.reason_codes.codes().len(),
        1,
        "the published list replaced the framework set rather than merging with it"
    );
    assert_eq!(
        rebuilt
            .reason_codes
            .for_action(ReasonAction::DrawerOpen)
            .count(),
        0,
        "so the framework's MAKING_CHANGE is gone, which is the operator's call to make"
    );
    assert_eq!(
        rebuilt
            .reason_codes
            .for_action(ReasonAction::VoidLine)
            .count(),
        1,
        "and the entry they did author is what a void now cites"
    );

    // Nothing published: the framework set stays, so the store keeps trading.
    let untouched = session_from_config(&base, &serde_json::json!({}));
    assert_eq!(
        untouched.reason_codes.codes().len(),
        base.reason_codes.codes().len(),
        "an absent node leaves the framework set in place (ADR-0001)"
    );
}

/// A malformed or empty `reason_codes` node leaves the store's pickers alone.
///
/// The cloud refuses to publish an empty list, but the edge cannot assume that: a node written
/// before that rule, hand-edited into the tree, or truncated in transit would otherwise take
/// every reason away from a trading store. So the edge applies the same floor from its own side.
#[test]
fn a_bad_reason_code_node_never_blanks_a_trading_stores_pickers() {
    let base = EdgeSession::bootstrap();
    let framework = base.reason_codes.codes().len();

    for bad in [
        serde_json::json!({ "reason_codes": { "codes": [] } }),
        serde_json::json!({ "reason_codes": "WASTE" }),
        serde_json::json!({ "reason_codes": { "codes": "not a list" } }),
        serde_json::json!({ "reason_codes": null }),
    ] {
        let rebuilt = session_from_config(&base, &bad);
        assert_eq!(
            rebuilt.reason_codes.codes().len(),
            framework,
            "document {bad} should have left the framework set standing"
        );
    }
}

/// The `fees` node (ADR-0159 decision 1) replaces the store's rules when it parses; absent, or
/// an empty list, it means no fee; unparseable, it leaves the rules the store had.
#[test]
fn a_fees_node_installs_its_rules_an_absent_one_means_none_and_a_bad_one_changes_nothing() {
    let rule = serde_json::json!({
        "fee_id": "01JQ0000000000000000000003",
        "code": "SERVICE",
        "display_name": "Service charge",
        "kind": "FEE_KIND_PERCENT",
        "rate": { "numerator": 5, "denominator": 100 },
    });
    let installed = session_from_config(
        &EdgeSession::bootstrap(),
        &serde_json::json!({ "fees": { "fees": [rule] } }),
    );
    let codes: Vec<&str> = installed
        .fees
        .fees
        .iter()
        .map(|fee| fee.code.as_str())
        .collect();
    assert_eq!(codes, ["SERVICE"]);

    for bad in [
        serde_json::json!({ "fees": "SERVICE" }),
        serde_json::json!({ "fees": null }),
        serde_json::json!({ "fees": { "fees": "not a list" } }),
        // A rule without the id every rule needs.
        serde_json::json!({ "fees": { "fees": [{ "code": "SERVICE" }] } }),
    ] {
        let kept = session_from_config(&installed, &bad);
        assert_eq!(
            kept.fees, installed.fees,
            "document {bad} should change nothing"
        );
    }
    for none in [
        serde_json::json!({}),
        serde_json::json!({ "fees": {} }),
        serde_json::json!({ "fees": { "fees": [] } }),
    ] {
        let cleared = session_from_config(&installed, &none);
        assert!(cleared.fees.fees.is_empty(), "document {none} means no fee");
    }
}
