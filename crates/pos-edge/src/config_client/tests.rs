// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

mod counter;
mod locale;
mod rollout;
mod staff;

use super::session_from_config;
use pos_proto::SalesChannel;
use pos_proto::ids::{MenuItemId, TaxClassId};
use pos_proto::menu::{MenuBook, MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::session::PublishedSession;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

use crate::app::EdgeSession;

fn item() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(500))
}

/// A config document with a compiled `menu` node pricing one item on the base session's channel.
fn document_with_menu(channel: SalesChannel) -> serde_json::Value {
    let catalog = MenuCatalog::new().with(MenuEntry::new(
        item(),
        DisplayName::new("Margherita"),
        Money::new(CurrencyCode::VND, 99_000),
        TaxClassId::new(Ulid::from_u128(1)),
    ));
    let book = MenuBook::new().with(channel, catalog);
    serde_json::json!({ "menu": serde_json::to_value(&book).expect("serialize") })
}

#[test]
fn a_synced_layout_node_becomes_the_tills_button_plan() {
    // C4: the node was authored, validated, published — and read by nobody, so every till in the
    // fleet drew the flat price book whatever an operator arranged.
    use pos_proto::display::{DisplayButton, DisplayCategory, DisplayPlan, LayoutBook};
    use pos_proto::ids::DisplayCategoryId;

    let base = EdgeSession::bootstrap();
    assert!(base.layout.is_empty(), "the bootstrap lays nothing out");

    let plan = DisplayPlan::new().with(DisplayCategory::flat(
        DisplayCategoryId::new(Ulid::from_u128(3)),
        DisplayName::new("Pizza"),
        vec![DisplayButton {
            menu_item_id: item(),
            label: DisplayName::new("Margherita"),
            position: None,
        }],
    ));
    let book = LayoutBook::new().with(base.sales_channel, plan);
    let document = serde_json::json!({ "layout": serde_json::to_value(&book).expect("serialize") });

    let rebuilt = session_from_config(&base, &document);
    let category = rebuilt.layout.categories().first().expect("one category");
    assert_eq!(category.name.as_str(), "Pizza");
    assert_eq!(
        category.buttons.first().map(|button| button.menu_item_id),
        Some(item())
    );
}

#[test]
fn a_layout_published_for_another_channel_does_not_lay_out_this_one() {
    // The same guard the price book keeps: a Grab layout must not arrange the till.
    use pos_proto::display::{DisplayCategory, DisplayPlan, LayoutBook};
    use pos_proto::ids::DisplayCategoryId;

    let base = EdgeSession::bootstrap(); // DineIn
    let plan = DisplayPlan::new().with(DisplayCategory::flat(
        DisplayCategoryId::new(Ulid::from_u128(3)),
        DisplayName::new("Grab"),
        Vec::new(),
    ));
    let book = LayoutBook::new().with(SalesChannel::Delivery, plan);
    let document = serde_json::json!({ "layout": serde_json::to_value(&book).expect("serialize") });

    let rebuilt = session_from_config(&base, &document);
    assert!(
        rebuilt.layout.is_empty(),
        "the till falls back to the flat price book, not another channel's arrangement"
    );
}

#[test]
fn an_integrations_node_is_applied_and_a_malformed_one_keeps_the_last() {
    use pos_proto::integrations::IntegrationFamily;

    let base = EdgeSession::bootstrap();
    assert!(
        base.integrations.is_empty(),
        "a box that never synced runs every offline path"
    );
    let document = serde_json::json!({ "integrations": { "integrations": [{
        "connection_id": "01J0000000000000000000CONN",
        "family": "INTEGRATION_FAMILY_CARD_TERMINAL",
        "provider_id": "card.sandbox",
        "display_name": "Counter terminal",
        "settings": { "address": "192.0.2.40" },
    }]}});
    let applied = session_from_config(&base, &document);
    assert_eq!(
        applied
            .integrations
            .in_family(IntegrationFamily::CardTerminal)
            .count(),
        1
    );

    // A publish that broke the node must not switch the store's terminal off mid-service.
    let broken = serde_json::json!({ "integrations": "not a node" });
    let kept = session_from_config(&applied, &broken);
    assert_eq!(kept.integrations, applied.integrations);
}

#[test]
fn a_shift_node_is_applied_a_malformed_one_keeps_the_last_and_an_absent_one_resets() {
    use pos_proto::shift::NoShiftSelling;

    let base = EdgeSession::bootstrap();
    assert_eq!(
        base.shift.no_shift_selling(),
        NoShiftSelling::Allow,
        "a box that never synced sells as it always has"
    );
    let refusing = session_from_config(
        &base,
        &serde_json::json!({ "shift": { "no_shift_selling": "NO_SHIFT_SELLING_REFUSE" } }),
    );
    assert_eq!(refusing.shift.no_shift_selling(), NoShiftSelling::Refuse);

    // A publish that broke the node keeps the store's rule rather than relaxing it mid-service.
    let kept = session_from_config(&refusing, &serde_json::json!({ "shift": "not a node" }));
    assert_eq!(kept.shift.no_shift_selling(), NoShiftSelling::Refuse);

    // A document without the node is one in which nothing sets the setting any more.
    let cleared = session_from_config(&refusing, &serde_json::json!({ "other": true }));
    assert_eq!(cleared.shift.no_shift_selling(), NoShiftSelling::Allow);
}

#[test]
fn a_session_node_is_applied_a_malformed_one_keeps_the_last_and_an_absent_one_resets() {
    let base = EdgeSession::bootstrap();
    assert_eq!(
        base.session_settings.lockout_attempts(),
        5,
        "a box that never synced locks out as it always has"
    );
    let strict = session_from_config(
        &base,
        &serde_json::json!({
            "session": { "lockout_attempts": 3, "lockout_minutes": 15, "sign_in_idle_timeout_minutes": 10 }
        }),
    );
    assert_eq!(strict.session_settings.lockout_attempts(), 3);
    assert_eq!(strict.session_settings.lockout_minutes(), 15);
    assert_eq!(
        strict.session_settings.sign_in_idle_timeout_minutes(),
        Some(10)
    );

    // A publish that broke the node keeps the store's lockout rather than relaxing it.
    for broken in [
        serde_json::json!({ "session": "not a node" }),
        serde_json::json!({ "session": { "lockout_attempts": "3" } }),
    ] {
        let kept = session_from_config(&strict, &broken);
        assert_eq!(kept.session_settings, strict.session_settings, "{broken}");
    }

    // A document without the node is one in which nothing sets these settings any more.
    let cleared = session_from_config(&strict, &serde_json::json!({ "other": true }));
    assert_eq!(cleared.session_settings, PublishedSession::default());
}

#[test]
fn a_qr_node_s_table_order_is_read_beside_its_guardrails_and_an_absent_node_resets_it() {
    use pos_proto::qr::{PublishedQr, TableOrder};

    let base = EdgeSession::bootstrap();
    assert_eq!(
        base.qr.table_order(),
        TableOrder::Separate,
        "a guest's order is its own order, as it always was"
    );
    let joining = session_from_config(
        &base,
        &serde_json::json!({ "qr": {
            "enabled": true,
            "staff_confirmation_required": false,
            "table_order": "TABLE_ORDER_JOIN",
        } }),
    );
    assert_eq!(joining.qr.table_order(), TableOrder::Join);
    assert!(
        !joining.qr_staff_confirmation_required,
        "the guardrail beside it is read as before"
    );

    let broken = serde_json::json!({ "qr": { "table_order": 7 } });
    assert_eq!(session_from_config(&joining, &broken).qr, joining.qr);

    let cleared = session_from_config(&joining, &serde_json::json!({ "other": true }));
    assert_eq!(cleared.qr, PublishedQr::default());
}

#[test]
fn a_printing_node_is_applied_a_malformed_one_keeps_the_last_and_an_absent_one_resets() {
    use pos_proto::printing::{PaperLanguage, PublishedPrinting, ReceiptLanguage};

    let base = EdgeSession::bootstrap();
    assert_eq!(
        base.printing,
        PublishedPrinting::default(),
        "prints as it always has"
    );
    let english = session_from_config(
        &base,
        &serde_json::json!({ "printing": {
            "receipt_language": "RECEIPT_LANGUAGE_EN",
            "receipt_printed_on_settle": false,
        } }),
    );
    assert_eq!(
        english.printing.receipt_language(),
        ReceiptLanguage::In(PaperLanguage::EN)
    );
    assert!(!english.printing.receipt_printed_on_settle());

    let broken = serde_json::json!({ "printing": { "receipt_printed_on_settle": "no" } });
    assert_eq!(
        session_from_config(&english, &broken).printing,
        english.printing
    );

    let cleared = session_from_config(&english, &serde_json::json!({ "other": true }));
    assert_eq!(cleared.printing, PublishedPrinting::default());
}

#[test]
fn a_receipt_node_is_applied_a_malformed_one_keeps_the_last_and_an_absent_one_resets() {
    use pos_proto::SalesChannel;
    use pos_proto::receipt::PublishedReceipt;

    let base = EdgeSession::bootstrap();
    assert_eq!(base.receipt, PublishedReceipt::default(), "no template");
    let templated = session_from_config(
        &base,
        &serde_json::json!({ "receipt": { "templates": {
            "base": { "footer_keys": ["receipt.footer.thanks"] },
            "custom_field_ids": "from a newer release"
        } } }),
    );
    assert!(
        templated
            .receipt
            .template_for(SalesChannel::Takeaway)
            .is_some()
    );
    let broken = serde_json::json!({ "receipt": { "templates": { "base": 7 } } });
    assert_eq!(
        session_from_config(&templated, &broken).receipt,
        templated.receipt
    );
    let cleared = session_from_config(&templated, &serde_json::json!({ "other": true }));
    assert_eq!(cleared.receipt, PublishedReceipt::default());
}

#[test]
fn a_synced_menu_node_becomes_the_sessions_catalog() {
    let base = EdgeSession::bootstrap(); // empty menu, DineIn channel
    assert!(
        base.menu.get(item()).is_none(),
        "the bootstrap menu is empty"
    );
    let document = document_with_menu(base.sales_channel);
    let rebuilt = session_from_config(&base, &document);
    assert!(
        rebuilt.menu.get(item()).is_some(),
        "the item is now priced from the synced menu node"
    );
}

#[test]
fn an_absent_menu_node_leaves_the_menu_unchanged() {
    let base = EdgeSession::bootstrap().with_menu(MenuCatalog::new().with(MenuEntry::new(
        item(),
        DisplayName::new("Existing"),
        Money::new(CurrencyCode::VND, 50_000),
        TaxClassId::new(Ulid::from_u128(1)),
    )));
    // A document with no `menu` node must not blank the trading store's price book.
    let rebuilt = session_from_config(&base, &serde_json::json!({ "other": true }));
    assert!(
        rebuilt.menu.get(item()).is_some(),
        "the existing menu survives a publish that carries no menu node"
    );
}

#[test]
fn a_malformed_menu_node_leaves_the_menu_unchanged() {
    let base = EdgeSession::bootstrap().with_menu(MenuCatalog::new().with(MenuEntry::new(
        item(),
        DisplayName::new("Existing"),
        Money::new(CurrencyCode::VND, 50_000),
        TaxClassId::new(Ulid::from_u128(1)),
    )));
    let rebuilt = session_from_config(&base, &serde_json::json!({ "menu": "not a book" }));
    assert!(
        rebuilt.menu.get(item()).is_some(),
        "a malformed menu node is ignored, not fatal"
    );
}

#[test]
fn capability_flags_in_the_document_rebuild_the_session_profile() {
    use pos_core::capability::Capability;

    // The bootstrap is full-service: tables on, pay-first off, KDS on.
    let base = EdgeSession::bootstrap();
    assert!(base.capabilities.enabled(Capability::Tables));
    assert!(!base.capabilities.enabled(Capability::PayFirst));

    // A publish that flips the store to pay-first (no tables) takes effect — the no-op M8 fixes.
    let rebuilt = session_from_config(
        &base,
        &serde_json::json!({ "tables_enabled": false, "pay_first_enabled": true }),
    );
    assert!(
        !rebuilt.capabilities.enabled(Capability::Tables),
        "table service turned off"
    );
    assert!(
        rebuilt.capabilities.enabled(Capability::PayFirst),
        "pay-first turned on"
    );
    // A flag the document does not name falls to its declared default (KDS defaults on).
    assert!(
        rebuilt.capabilities.enabled(Capability::Kds),
        "an unnamed flag takes its default once the profile names any flag"
    );
}

#[test]
fn qr_ordering_s_switch_is_read_as_published_and_only_its_false_beside_qr_enabled_is_off() {
    use pos_core::capability::Capability;

    let read =
        |document: serde_json::Value| session_from_config(&EdgeSession::bootstrap(), &document);

    // Not published: the flag reads as its default in the profile, and as unset here.
    let unset = read(serde_json::json!({ "qr": { "enabled": true } }));
    assert_eq!(unset.explicit(Capability::QrOrdering), None);
    assert!(!unset.qr_ordering_switched_off());

    // Published off, by a cloud that knows the switch: `qr.enabled` is off beside it.
    let off = read(serde_json::json!({
        "qr_ordering_enabled": false,
        "qr": { "enabled": false },
    }));
    assert_eq!(off.explicit(Capability::QrOrdering), Some(false));
    assert!(off.qr_ordering_switched_off());

    // The flag's `false` from before the switch, beside a guest page that was on, or unset.
    for stale in [
        serde_json::json!({ "qr_ordering_enabled": false }),
        serde_json::json!({ "qr_ordering_enabled": false, "qr": { "enabled": true } }),
    ] {
        let session = read(stale.clone());
        assert_eq!(session.explicit(Capability::QrOrdering), Some(false));
        assert!(
            !session.qr_ordering_switched_off(),
            "a flag nothing read is not the switch: {stale}"
        );
    }

    let on = read(serde_json::json!({ "qr_ordering_enabled": true, "qr": { "enabled": true } }));
    assert_eq!(on.explicit(Capability::QrOrdering), Some(true));
    assert!(!on.qr_ordering_switched_off());

    // Each document is read whole: one that no longer sets the flag sets nothing here.
    let later = session_from_config(&off, &serde_json::json!({ "tips_enabled": true }));
    assert_eq!(later.explicit(Capability::QrOrdering), None);
    assert!(!later.qr_ordering_switched_off());
}

#[test]
fn a_document_naming_no_capability_flags_leaves_the_profile_unchanged() {
    use pos_core::capability::{Capability, CapabilityContext};

    // Seed a non-default profile (counter: pay-first + queue number + tips, no tables).
    let base = EdgeSession::bootstrap().with_capabilities(CapabilityContext::counter());
    assert!(base.capabilities.enabled(Capability::PayFirst));
    assert!(!base.capabilities.enabled(Capability::Tables));

    // A publish that carries no known flag key must not reset the profile to defaults.
    let rebuilt = session_from_config(&base, &serde_json::json!({ "other": true }));
    assert!(
        rebuilt.capabilities.enabled(Capability::PayFirst),
        "a publish naming no flags leaves the profile unchanged"
    );
    assert!(!rebuilt.capabilities.enabled(Capability::Tables));
}

#[test]
fn a_floor_and_stations_document_rebuild_the_session_plans() {
    use pos_proto::floor::{
        FloorArea, FloorPlan, FloorTable, KitchenStation, RoutingRule, StationPlan,
    };
    use pos_proto::ids::{AreaId, StationId, TableId};

    let table_id = TableId::new(Ulid::from_u128(0xA1));
    let station_id = StationId::new(Ulid::from_u128(1));
    let floor = FloorPlan::new().with(FloorArea::top(
        AreaId::new(Ulid::from_u128(1)),
        DisplayName::new("Terrace"),
        vec![FloorTable {
            table_id,
            label: DisplayName::new("T1"),
            seats: 4,
            position: None,
        }],
    ));
    let stations = StationPlan::new()
        .with_station(KitchenStation {
            station_id,
            name: DisplayName::new("Oven"),
            backup_station_id: None,
            late_after_seconds: None,
            ticket_language: pos_proto::wire_enum::Open::default(),
        })
        .with_rule(RoutingRule {
            station_id,
            menu_item_id: Some(item()),
            course_id: None,
        });
    let document = serde_json::json!({
        "floor": serde_json::to_value(&floor).expect("floor"),
        "stations": serde_json::to_value(&stations).expect("stations"),
    });

    let rebuilt = session_from_config(&EdgeSession::bootstrap(), &document);
    assert_eq!(rebuilt.floor.tables().count(), 1);
    assert!(rebuilt.floor.table(table_id).is_some());
    // The fired-line resolver derives the station from the published routing (ADR-0072).
    assert_eq!(rebuilt.resolve_station(item(), None), Some(station_id));
}

#[test]
fn a_tax_document_rebuilds_the_session_rate_table() {
    use pos_proto::locale::{TaxRate, TaxRateTable};

    let class = TaxClassId::new(Ulid::from_u128(0x7A));
    let table = TaxRateTable::new()
        .with(class, SalesChannel::DineIn, TaxRate::from_percent(8))
        .with(class, SalesChannel::Takeaway, TaxRate::from_percent(10));
    let document = serde_json::json!({ "tax": serde_json::to_value(&table).expect("tax") });

    let rebuilt = session_from_config(&EdgeSession::bootstrap(), &document);
    assert_eq!(
        rebuilt.tax_rates.rate_for(class, SalesChannel::DineIn),
        Some(TaxRate::from_percent(8))
    );
    assert_eq!(
        rebuilt.tax_rates.rate_for(class, SalesChannel::Takeaway),
        Some(TaxRate::from_percent(10))
    );

    // No `tax` node: the bootstrap default table survives (a bad publish never blanks tax).
    let base = EdgeSession::bootstrap();
    let no_node = session_from_config(&base, &serde_json::json!({ "other": true }));
    assert!(
        !no_node.tax_rates.is_empty(),
        "an absent tax node leaves the table"
    );
}

/// A row that names a component in free text is applied, so its rate is charged, and the log
/// says once which class has no breakdown and why, naming the class and not the text
/// (ADR-0168 decision 2).
#[test]
fn a_tax_row_named_in_free_text_is_applied_and_logged_by_its_class() {
    use std::io;
    use std::sync::{Arc, Mutex, PoisonError};

    use pos_proto::locale::{TaxComponent, TaxRate, TaxRateTable};

    /// What the log was given.
    #[derive(Clone, Default)]
    struct Said(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Said {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let class = TaxClassId::new(Ulid::from_u128(0x7B));
    let applied = |first: &str| {
        let table = TaxRateTable::new().with_components(
            class,
            SalesChannel::DineIn,
            TaxRate::from_percent(5),
            vec![
                TaxComponent::new(first, TaxRate::from_basis_points(250)),
                TaxComponent::new("SGST", TaxRate::from_basis_points(250)),
            ],
        );
        let document = serde_json::json!({ "tax": serde_json::to_value(&table).expect("tax") });
        let said = Said::default();
        let writer = said.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let session = tracing::subscriber::with_default(subscriber, || {
            session_from_config(&EdgeSession::bootstrap(), &document)
        });
        let text = String::from_utf8_lossy(&said.0.lock().unwrap_or_else(PoisonError::into_inner))
            .into_owned();
        (session, text)
    };

    let (session, said) = applied("Central GST");
    assert_eq!(
        session.tax_rates.rate_for(class, SalesChannel::DineIn),
        Some(TaxRate::from_percent(5)),
        "the row is applied, and its rate is what the store charges"
    );
    assert!(
        said.contains("not a token") && said.contains(&class.to_string()),
        "{said}"
    );
    assert!(!said.contains("Central GST"), "{said}");

    let (_, said) = applied("CGST");
    assert!(!said.contains("not a token"), "{said}");
}

/// The `backup` node's interval reaches the session the archive loop reads: none where the node
/// sets none, sets one out of bounds, or is gone, and the last where it cannot be read
/// (ADR-0160 decision 6).
#[test]
fn the_backup_node_sets_the_archive_interval_and_none_otherwise() {
    let interval = |base: &EdgeSession, node: serde_json::Value| {
        session_from_config(base, &serde_json::json!({ "backup": node }))
            .backup
            .interval_hours()
    };
    let base = EdgeSession::bootstrap();
    assert_eq!(base.backup.interval_hours(), None, "the box's own interval");
    let six = session_from_config(
        &base,
        &serde_json::json!({ "backup": { "interval_hours": 6 } }),
    );
    assert_eq!(six.backup.interval_hours(), Some(6));
    for unread in [
        serde_json::json!({}),
        serde_json::json!({ "interval_hours": 0 }),
        serde_json::json!({ "interval_hours": 169 }),
    ] {
        assert_eq!(interval(&six, unread.clone()), None, "{unread}");
    }
    assert_eq!(
        session_from_config(&six, &serde_json::json!({}))
            .backup
            .interval_hours(),
        None,
        "a document with no backup node carries no setting"
    );
    for unreadable in [
        serde_json::json!("not a node"),
        serde_json::json!({ "interval_hours": "6" }),
    ] {
        assert_eq!(
            interval(&six, unreadable.clone()),
            Some(6),
            "a node that cannot be read keeps the interval the store had: {unreadable}"
        );
    }
}

#[test]
fn a_qr_node_toggles_staff_confirmation_and_defaults_on() {
    // The bootstrap holds guest orders for staff (ADR-0057).
    let base = EdgeSession::bootstrap();
    assert!(base.qr_staff_confirmation_required);

    // Publishing `qr.staff_confirmation_required = false` turns the hold off (ADR-0080, M7).
    let off = session_from_config(
        &base,
        &serde_json::json!({ "qr": { "staff_confirmation_required": false } }),
    );
    assert!(!off.qr_staff_confirmation_required);

    // A publish with no `qr` node leaves the prior value untouched (never-blank).
    let unchanged = session_from_config(&off, &serde_json::json!({ "other": true }));
    assert!(!unchanged.qr_staff_confirmation_required);
}

#[test]
fn the_edge_bounds_event_retention_as_the_cloud_does() {
    // Both sides take the bounds from the `retention` node's type in `pos-proto`; this pins the
    // numbers, as `pos_cloud`'s own test does.
    assert_eq!(crate::app::EVENT_LOG_DAYS, 30..=3650);
}

#[test]
fn no_placement_is_the_safe_state_because_every_default_ring_is_more_exposed() {
    use pos_core::ota::{
        DeviceState, ReleaseVersion, Ring, RolloutDecision, SkipReason, decide_rollout,
    };

    // A rollout at its first stage: open to the lab ring only, with the fleet ramp still at 0 %.
    // This is the least-proven moment in any update's life — it has reached the test cohort and
    // nothing else.
    let document = serde_json::json!({
        "fleet_update": {
            "target_version": "1.4.0",
            "min_ring": "lab",
            "rollout_percent": 0,
            "signing_key_id": "a1a1a1a1a1a1a1a1",
        },
    });
    let session = session_from_config(&EdgeSession::bootstrap(), &document);
    let rollout = session.fleet_update.as_ref().expect("a rollout arrived");
    assert!(
        session.device_ota.is_none(),
        "a document that places no device leaves the placement unset"
    );

    let placed = |ring, canary_bucket| DeviceState {
        current: ReleaseVersion::new(1, 3, 0),
        ring,
        canary_bucket,
        last_self_test: None,
    };

    // This is why `device_ota` is an `Option` and not a field with a default. `Ring::Lab` reads
    // like the cautious choice and is the least cautious one available: lab is the first ring a
    // rollout opens to and it is exempt from the canary ramp entirely, so a device defaulted to
    // Lab installs at the stage where an update has been proven on nothing. It would be first in
    // line, not last.
    assert_eq!(
        decide_rollout(
            &placed(Ring::Lab, 0),
            &rollout.update,
            &rollout.revoked_keys
        ),
        RolloutDecision::Install,
        "a Lab default would take a lab-only, unramped update immediately"
    );
    // A real fleet placement waits for the ramp to reach its bucket. Waiting is the whole
    // behaviour a rollout exists to produce, and it is only available to a device the cloud has
    // actually placed — `min_ring` is a floor, so this same lab-stage rollout is already visible
    // to every ring and the ramp is the only thing holding the fleet back.
    assert_eq!(
        decide_rollout(
            &placed(Ring::Fleet, 0),
            &rollout.update,
            &rollout.revoked_keys
        ),
        RolloutDecision::Skip(SkipReason::NotInCanaryYet),
        "a placed fleet device waits for its bucket"
    );
    // Which is why bucket 0 is not a safe default either: it is the first fleet device in, at the
    // very first point of the ramp. There is no placement that means "wait for a real one".
    let ramping = pos_core::ota::PublishedUpdate {
        fleet_rollout_percent: 1,
        ..rollout.update
    };
    assert_eq!(
        decide_rollout(&placed(Ring::Fleet, 0), &ramping, &rollout.revoked_keys),
        RolloutDecision::Install,
        "a bucket-0 default installs the moment the ramp leaves zero"
    );
}
