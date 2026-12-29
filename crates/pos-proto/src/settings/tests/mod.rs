// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's tests: the shapes, the renderings, and every entry read back through its node.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{
    Confirm, ConfirmWhen, DOC_PATH, SNAPSHOT_PATH, Setting, SettingKind, SettingScope,
    SettingShape, SettingUnit, ValueRefusal, register, render_markdown, render_markdown_of,
    render_snapshot, render_snapshot_of,
};
use crate::backup::{DEFAULT_INTERVAL_HOURS, PublishedBackup};
use crate::billing::PublishedBilling;
use crate::config_history::PublishedConfigHistory;
use crate::counter::PublishedCounter;
use crate::locale::LocaleSettings;
use crate::order_relay::PublishedOrderRelay;
use crate::package::PublishedPackage;
use crate::people::PublishedPermissions;
use crate::printing::{DEFAULT_FONT_SIZE_DOTS, PublishedPrinting};
use crate::qr::PublishedQr;
use crate::receipt::PublishedReceipt;
use crate::session::{DEFAULT_SIGN_IN_IDLE_TIMEOUT_MINUTES, PublishedSession};
use crate::shift::PublishedShift;
use crate::tender_keys::PublishedTenderKeys;
use crate::wire_enum::WireEnum;

fn committed(path: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// Compares a rendering with its committed file, or rewrites the file under
/// `POS_UPDATE_SNAPSHOTS=1`. Opt-in, because a check that fixes itself is not a check.
fn check_committed(path: &str, rendered: &str) {
    let file = committed(path);
    if std::env::var_os("POS_UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&file, rendered).expect("write the committed file");
        return;
    }
    let on_disk = std::fs::read_to_string(&file)
        .unwrap_or_else(|_| panic!("{path} is missing. Generate it with:\n\n    just snapshot\n"));
    assert!(
        on_disk == rendered,
        "{path} no longer matches the register in crates/pos-proto/src/settings.rs. \
         Regenerate it with:\n\n    just snapshot\n"
    );
}

/// A whole-number setting built here rather than taken from the register, so these tests pin the
/// shape and do not move when a register entry does.
fn seconds() -> Setting {
    Setting {
        node: "example",
        field: "wait_seconds",
        shape: SettingShape::Int {
            min: 0,
            max: 3600,
            unit: SettingUnit::Seconds,
            default: 0,
            preset: Some(120),
        },
        scopes: &[SettingScope::Tenant, SettingScope::Store],
        since: "0.15.0",
        confirm: None,
        summary: "How long to wait.",
    }
}

/// A choice built here whose second value needs a recorded confirmation (ADR-0169).
fn confirmed_choice() -> Setting {
    Setting {
        node: "example",
        field: "drawer_owner",
        shape: SettingShape::Choice {
            values: vec!["OWNER_SHARED", "OWNER_ONE_PERSON"],
            default: "OWNER_SHARED",
            preset: None,
        },
        scopes: &[SettingScope::Tenant, SettingScope::Store],
        since: "0.15.0",
        confirm: Some(Confirm {
            when: ConfirmWhen::Value("OWNER_ONE_PERSON"),
            notice: "settings.item.example.drawer_owner.confirm",
        }),
        summary: "Whose a drawer is.",
    }
}

/// An on-or-off setting built here, for the same reason.
fn switch() -> Setting {
    Setting {
        node: "example",
        field: "print_on_settle",
        shape: SettingShape::Bool {
            default: true,
            preset: None,
        },
        scopes: &[SettingScope::Store],
        since: "0.15.0",
        confirm: None,
        summary: "Whether to print.",
    }
}

#[test]
fn the_committed_settings_snapshot_matches_the_register() {
    check_committed(SNAPSHOT_PATH, &render_snapshot());
}

#[test]
fn the_committed_configuration_doc_matches_the_register_snapshot() {
    // Named for `just snapshot`, which regenerates every test of this crate whose name says
    // "snapshot".
    check_committed(DOC_PATH, &render_markdown());
}

#[test]
fn the_renderings_are_deterministic() {
    assert_eq!(render_snapshot(), render_snapshot());
    assert_eq!(render_markdown(), render_markdown());
}

#[test]
fn a_choice_takes_one_of_its_tokens_and_nothing_else() {
    let Some(choice) = register()
        .into_iter()
        .find(|setting| setting.kind() == SettingKind::Choice)
    else {
        panic!("the register has a choice");
    };
    assert_eq!(choice.check(&json!("NO_SHIFT_SELLING_REFUSE")), Ok(()));
    for wrong in [
        json!("NO_SHIFT_SELLING_LATER"),
        json!(1),
        json!(true),
        Value::Null,
    ] {
        assert_eq!(
            choice.check(&wrong),
            Err(ValueRefusal::NotOneOfItsValues),
            "{wrong}"
        );
    }
}

#[test]
fn a_whole_number_takes_a_whole_number_from_its_minimum_to_its_maximum() {
    let setting = seconds();
    for good in [0, 1, 120, 3600] {
        assert_eq!(setting.check(&json!(good)), Ok(()), "{good}");
    }
    for outside in [-1, 3601, i64::MIN, i64::MAX] {
        assert_eq!(
            setting.check(&json!(outside)),
            Err(ValueRefusal::OutOfRange),
            "{outside}"
        );
    }
    // The JSON type is the contract: the edge reads an integer, so a float, a string or a
    // boolean that a lenient reader might coerce is refused here rather than misread there.
    for wrong in [
        json!(1.5),
        json!(120.0),
        json!("120"),
        json!(true),
        Value::Null,
        json!(u64::MAX),
    ] {
        assert_eq!(
            setting.check(&wrong),
            Err(ValueRefusal::NotAWholeNumber),
            "{wrong}"
        );
    }
    assert_eq!(setting.takes(), "a whole number from 0 to 3600");
}

#[test]
fn a_switch_takes_true_or_false_and_nothing_else() {
    let setting = switch();
    assert_eq!(setting.check(&json!(true)), Ok(()));
    assert_eq!(setting.check(&json!(false)), Ok(()));
    for wrong in [json!("true"), json!(1), json!(0), Value::Null] {
        assert_eq!(
            setting.check(&wrong),
            Err(ValueRefusal::NotTrueOrFalse),
            "{wrong}"
        );
    }
}

const V1: &str = "01J00000000000000000000V01";
const V2: &str = "01J00000000000000000000V02";

/// An identifier takes a ULID string or `null`; a list takes distinct ULID strings, at most its
/// maximum. Neither is a free-text field.
#[test]
fn an_identifier_takes_a_ulid_or_none_and_a_list_takes_distinct_ulids_up_to_its_maximum() {
    let one = SettingShape::Ulid;
    let setting = |shape: SettingShape| Setting {
        node: "example",
        field: "version_id",
        shape,
        scopes: &[SettingScope::Tenant],
        since: "0.0.0",
        confirm: None,
        summary: "An identifier.",
    };
    let id = setting(one);
    assert_eq!(id.kind(), SettingKind::Ulid);
    assert_eq!(id.default_value(), Value::Null);
    assert_eq!(id.check(&json!(V1)), Ok(()));
    assert_eq!(id.check(&Value::Null), Ok(()));
    for wrong in [json!("not-a-ulid"), json!(1), json!([V1])] {
        assert_eq!(
            id.check(&wrong),
            Err(ValueRefusal::NotAnIdentifier),
            "{wrong}"
        );
    }

    let category = setting(SettingShape::DisplayCategory);
    assert_eq!(category.kind(), SettingKind::DisplayCategory);
    assert_eq!(category.default_value(), Value::Null);
    assert_eq!(category.check(&json!(V1)), Ok(()));
    assert_eq!(category.check(&Value::Null), Ok(()));
    assert_eq!(
        category.check(&json!("Pizza")),
        Err(ValueRefusal::NotAnIdentifier)
    );

    let list = setting(SettingShape::UlidList { max: 2 });
    assert_eq!(list.kind(), SettingKind::UlidList);
    assert_eq!(list.default_value(), json!([]));
    assert_eq!(list.check(&json!([V1, V2])), Ok(()));
    assert_eq!(list.check(&json!([])), Ok(()));
    assert_eq!(
        list.check(&json!([V1, V2, "01J00000000000000000000V03"])),
        Err(ValueRefusal::OutOfRange)
    );
    for wrong in [json!([V1, V1]), json!([V1, "x"]), json!(V1), Value::Null] {
        assert_eq!(
            list.check(&wrong),
            Err(ValueRefusal::NotAnIdentifier),
            "{wrong}"
        );
    }
    assert!(render_snapshot_of(&[list]).contains("example.version_id\tmax=2\n"));
}

#[test]
fn a_whole_number_and_a_switch_carry_their_values_as_json() {
    assert_eq!(seconds().kind(), SettingKind::Int);
    assert_eq!(seconds().default_value(), json!(0));
    assert_eq!(seconds().preset_value(), Some(json!(120)));
    assert_eq!(switch().kind(), SettingKind::Bool);
    assert_eq!(switch().default_value(), json!(true));
    assert_eq!(switch().preset_value(), None);
}

#[test]
fn the_snapshot_names_a_whole_numbers_bounds_and_unit_and_a_switchs_two_values() {
    let snapshot = render_snapshot_of(&[seconds(), switch()]);
    for line in [
        "example.wait_seconds",
        "example.wait_seconds\tkind=SETTING_KIND_INT",
        "example.wait_seconds\tmin=0",
        "example.wait_seconds\tmax=3600",
        "example.wait_seconds\tunit=SETTING_UNIT_SECONDS",
        "example.wait_seconds\tdefault=0",
        "example.wait_seconds\tpreset=120",
        "example.wait_seconds\tscope=SETTING_SCOPE_TENANT",
        "example.print_on_settle\tkind=SETTING_KIND_BOOL",
        "example.print_on_settle\tvalue=false",
        "example.print_on_settle\tvalue=true",
        "example.print_on_settle\tdefault=true",
    ] {
        assert!(
            snapshot.lines().any(|held| held == line),
            "the snapshot has no line `{line}`:\n{snapshot}"
        );
    }
    assert!(
        !snapshot.contains("print_on_settle\tpreset="),
        "a switch with no preset has no preset line"
    );
    assert!(
        !snapshot.contains("wait_seconds\tvalue="),
        "a whole number is held by its bounds, not by a list of values"
    );
}

#[test]
fn the_register_names_a_whole_numbers_bounds_in_its_unit() {
    let markdown = render_markdown_of(&[seconds(), switch()]);
    assert!(markdown.contains(
        "| `example.wait_seconds` | a whole number of seconds, `0` to `3600` | `0` | `120` |"
    ));
    assert!(
        markdown.contains("| `example.print_on_settle` | `true`, `false` | `true` | the default |")
    );
}

#[test]
fn every_key_is_unique_and_snake_case() {
    let mut seen = BTreeSet::new();
    for setting in register() {
        let key = setting.key();
        assert!(seen.insert(key.clone()), "{key} is registered twice");
        for part in [setting.node, setting.field] {
            assert!(
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{key}: `{part}` is not snake_case"
            );
        }
    }
}

/// The facts every setting must hold, whatever its shape: a default it takes, a preset it takes
/// that is not the default, a scope, a release and a sentence.
fn assert_well_formed(setting: &Setting) {
    let key = setting.key();
    assert_eq!(
        setting.check(&setting.default_value()),
        Ok(()),
        "{key}: the default is not a value it takes"
    );
    if let Some(preset) = setting.preset_value() {
        assert_eq!(
            setting.check(&preset),
            Ok(()),
            "{key}: the preset is not a value it takes"
        );
        assert_ne!(
            preset,
            setting.default_value(),
            "{key}: a preset equal to the default gives a new store nothing"
        );
    }
    match &setting.shape {
        SettingShape::Choice { values, .. } => {
            assert!(!values.is_empty(), "{key} takes no value");
        }
        SettingShape::Int { min, max, unit, .. } => {
            assert!(min <= max, "{key}: its bounds are the wrong way round");
            assert_ne!(*unit, SettingUnit::Unspecified, "{key} counts nothing");
        }
        SettingShape::Bool { .. }
        | SettingShape::Ulid
        | SettingShape::DisplayCategory
        | SettingShape::ReceiptTemplates
        | SettingShape::OrderTypes
        | SettingShape::SaleSources
        | SettingShape::Wording
        | SettingShape::PrintBindings
        | SettingShape::DocumentTemplates => {}
        SettingShape::UlidList { max } | SettingShape::LanguageList { max } => {
            assert!(*max > 0, "{key} holds nothing");
        }
    }
    assert!(!setting.scopes.is_empty(), "{key} can be set nowhere");
    assert!(
        !setting.scopes.contains(&SettingScope::Unspecified),
        "{key} names an unspecified scope"
    );
    if let Some(confirm) = setting.confirm {
        assert_eq!(
            confirm.notice,
            format!("settings.item.{key}.confirm"),
            "{key}: the notice is not under the setting's own translation key"
        );
        if confirm.when == ConfirmWhen::Lowered {
            assert_eq!(
                setting.kind(),
                SettingKind::Int,
                "{key} is no number to lower"
            );
            // A new store would be given a smaller number than the default, and nobody asked.
            assert_eq!(setting.preset_value(), None, "{key} has a preset");
        }
    }
    if let Some(value) = setting.confirm.and_then(|confirm| confirm.when.value()) {
        let value = json!(value);
        assert_eq!(
            setting.check(&value),
            Ok(()),
            "{key}: the value it confirms is not a value it takes"
        );
        // ADR-0169 decision 1: a store runs a confirmed value only after somebody confirmed
        // it, so neither what a store runs unset nor what a new store is given may be one.
        assert_ne!(
            value,
            setting.default_value(),
            "{key}: the default needs confirming"
        );
        assert_ne!(
            Some(value),
            setting.preset_value(),
            "{key}: a new store would be given a value nobody confirmed"
        );
    }
    assert!(!setting.since.is_empty(), "{key} names no release");
    assert!(
        !setting.summary.is_empty(),
        "{key} says nothing about itself"
    );
}

#[test]
fn every_setting_has_a_default_and_a_preset_it_takes_a_scope_and_a_release() {
    for setting in register() {
        assert_well_formed(&setting);
    }
    // And the two built here hold to the same rules.
    assert_well_formed(&seconds());
    assert_well_formed(&switch());
    assert_well_formed(&confirmed_choice());
}

#[test]
#[should_panic(expected = "a new store would be given a value nobody confirmed")]
fn a_preset_that_needs_confirming_is_not_well_formed() {
    let mut setting = confirmed_choice();
    setting.shape = SettingShape::Choice {
        values: vec!["OWNER_SHARED", "OWNER_ONE_PERSON"],
        default: "OWNER_SHARED",
        preset: Some("OWNER_ONE_PERSON"),
    };
    assert_well_formed(&setting);
}

#[test]
#[should_panic(expected = "the default needs confirming")]
fn a_default_that_needs_confirming_is_not_well_formed() {
    let mut setting = confirmed_choice();
    setting.shape = SettingShape::Choice {
        values: vec!["OWNER_SHARED", "OWNER_ONE_PERSON"],
        default: "OWNER_ONE_PERSON",
        preset: None,
    };
    assert_well_formed(&setting);
}

#[test]
fn only_the_value_a_setting_confirms_needs_confirming() {
    let setting = confirmed_choice();
    assert!(setting.needs_confirming(&json!("OWNER_ONE_PERSON")));
    assert!(!setting.needs_confirming(&json!("OWNER_SHARED")));
    assert!(!setting.needs_confirming(&json!(1)));
    assert!(!setting.needs_confirming(&Value::Null));
    assert!(!seconds().needs_confirming(&json!(120)));
    assert!(!switch().needs_confirming(&json!(false)));
}

#[test]
fn a_confirmed_value_is_a_line_of_the_snapshot_and_marked_in_the_register() {
    let snapshot = render_snapshot_of(&[confirmed_choice()]);
    assert!(
        snapshot
            .lines()
            .any(|line| line == "example.drawer_owner\tconfirm=OWNER_ONE_PERSON"),
        "{snapshot}"
    );
    assert!(!render_snapshot_of(&[switch()]).contains("\tconfirm="));

    let markdown = render_markdown_of(&[confirmed_choice()]);
    assert!(markdown.contains(
        "| `example.drawer_owner` | `OWNER_SHARED`, `OWNER_ONE_PERSON`; `OWNER_ONE_PERSON` is \
         confirmed | `OWNER_SHARED` |"
    ));
    assert!(markdown.contains("A value marked **confirmed**"));
    assert!(
        !render_markdown_of(&[switch()]).contains("**confirmed**"),
        "the page explains a confirmed value only where the register has one"
    );
}

/// The values a test reads back through a setting's node: every token of a choice; a whole
/// number's bounds, default and preset; both values of a switch.
fn samples(setting: &Setting) -> Vec<Value> {
    match &setting.shape {
        SettingShape::Choice { values, .. } => values.iter().map(|value| json!(value)).collect(),
        SettingShape::Int {
            min,
            max,
            default,
            preset,
            ..
        } => [Some(*min), Some(*max), Some(*default), *preset]
            .into_iter()
            .flatten()
            .map(|value| json!(value))
            .collect(),
        SettingShape::Bool { .. } => vec![json!(false), json!(true)],
        SettingShape::Ulid | SettingShape::DisplayCategory => vec![Value::Null, json!(V1)],
        SettingShape::UlidList { .. } => vec![json!([]), json!([V1, V2])],
        SettingShape::ReceiptTemplates => vec![
            json!({}),
            json!({
                "base": {
                    "header_keys": ["receipt.header.welcome"],
                    "footer_keys": ["receipt.footer.thanks"],
                    "sections": { "payments": false, "second_language": false },
                    "custom_field_ids": [V1],
                    "person_copy": ["PERSON_COPY_RECORD_SLIP"]
                },
                "channels": { "SALES_CHANNEL_TAKEAWAY": { "footer_keys": ["receipt.footer.go"] } }
            }),
        ],
        // Fake configuration only (ADR-0260).
        SettingShape::OrderTypes => vec![
            setting.default_value(),
            json!([
                { "order_type": "ORDER_TYPE_TAKEAWAY", "base_order_type": "ORDER_TYPE_TAKEAWAY",
                  "default": true },
                { "order_type": "ORDER_TYPE_PICKUP", "base_order_type": "ORDER_TYPE_TAKEAWAY",
                  "names": { "en": "Pick-up", "vi": "Tự đến lấy" },
                  "applies_to_sources": ["SALE_SOURCE_APP"] },
                { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN",
                  "active": false }
            ]),
        ],
        // Fake wording only (ADR-0273).
        SettingShape::Wording => vec![
            json!({}),
            json!({
                "ja": { "pay.total": "合計", "floor.seats": "{count, plural, other {# 名様}}" },
                "vi": { "pay.total": "Tổng cộng" }
            }),
        ],
        SettingShape::LanguageList { .. } => vec![json!([]), json!(["ja"])],
        // Fake identifiers only (ADR-0297).
        SettingShape::PrintBindings => vec![
            json!([]),
            json!([
                { "binding_id": "tickets_twice", "when": "sales.order_line.fired",
                  "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
                  "target": "PRINT_TARGET_LINE_STATION", "copies": 2 },
                { "binding_id": "bill_check_at_bar", "when": "billing.check.printed",
                  "document_kind": "PRINT_DOCUMENT_KIND_PRE_BILL",
                  "target": "PRINT_TARGET_PRINTER", "device_id": V1, "copies": 1 }
            ]),
        ],
        SettingShape::DocumentTemplates => vec![
            json!([]),
            json!([
                { "template_id": "kitchen_big",
                  "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
                  "header_keys": ["ticket.header.allergens"] }
            ]),
        ],
        SettingShape::SaleSources => vec![
            json!([]),
            json!([
                { "source": "SALE_SOURCE_HOTLINE", "names": { "en": "Hotline", "vi": "Tổng đài" } },
                { "source": "SALE_SOURCE_KIOSK", "names": { "en": "Kiosk" }, "active": false }
            ]),
        ],
    }
}

/// What the `qr` node's reader runs for `field`, from `document` ([`read_back`]'s QR arm).
fn qr_read_back(document: Value, field: &str) -> Option<Value> {
    let qr: PublishedQr = serde_json::from_value(document).ok()?;
    match field {
        "table_order" => Some(json!(qr.table_order().as_wire())),
        "kitchen_release" => Some(json!(qr.kitchen_release().as_wire())),
        "open_from_minute" => Some(json!(qr.open_window().0)),
        "open_until_minute" => Some(json!(qr.open_window().1)),
        "auto_fire_from_minute" => Some(json!(qr.auto_fire_window().0)),
        "auto_fire_until_minute" => Some(json!(qr.auto_fire_window().1)),
        "kitchen_release_outside_hours" => {
            Some(json!(qr.kitchen_release_outside_hours().as_wire()))
        }
        "sold_out_display" => Some(json!(qr.sold_out_display().as_wire())),
        "menu_refresh_secs" => Some(json!(qr.menu_refresh_secs())),
        "guest_reads_per_window" => Some(json!(qr.guest_reads_per_window())),
        "status_shows_reason" => Some(json!(qr.status_shows_reason())),
        "offline_after_secs" => Some(json!(qr.offline_after_secs().unwrap_or(0))),
        "queued_order_expiry_secs" => Some(json!(qr.queued_order_expiry_secs().unwrap_or(0))),
        "status_poll_secs" => Some(json!(qr.status_poll_secs())),
        "status_stream_idle_secs" => Some(json!(qr.status_stream_idle_secs())),
        "status_streams_per_store" => Some(json!(qr.status_streams_per_store())),
        _ => None,
    }
}

/// Reads one field of a node back through the node's own type, as the edge reads it — from a
/// node carrying `value`, or from an empty node when `value` is `None`.
///
/// A setting on a node this function has no arm for fails the tests below, so a new node cannot
/// join the register without the reader that proves the register right about it.
/// The `counter` node's fields, read the way the edge reads them (ADR-0160, ADR-0265).
fn read_back_counter(field: &str, document: Value) -> Option<Value> {
    let counter: PublishedCounter = serde_json::from_value(document).ok()?;
    match field {
        "walk_in_channel" => Some(json!(counter.walk_in_channel().as_wire())),
        "delivery_recipient" => Some(json!(counter.delivery_recipient().as_wire())),
        "delivery_recipient_retention_days" => {
            Some(json!(counter.delivery_recipient_retention_days()))
        }
        _ => None,
    }
}

/// The `wording` node's fields, read the way the edge reads them (ADR-0273).
fn read_back_wording(field: &str, document: Value) -> Option<Value> {
    let node: crate::wording::PublishedWording = serde_json::from_value(document).ok()?;
    match field {
        "till" => serde_json::to_value(node.till).ok(),
        "console" => serde_json::to_value(node.console).ok(),
        "reviewed_languages" => Some(json!(node.reviewed_languages)),
        _ => None,
    }
}

fn read_back(node: &str, field: &str, value: Option<&Value>) -> Option<Value> {
    let document = value.map_or_else(|| json!({}), |value| json!({ field: value }));
    match node {
        PublishedShift::NODE => {
            let shift: PublishedShift = serde_json::from_value(document).ok()?;
            match field {
                "no_shift_selling" => Some(json!(shift.no_shift_selling().as_wire())),
                "opening_float_minor" => Some(json!(shift.opening_float_minor())),
                "blind_close" => Some(json!(shift.blind_close())),
                "drawer_model" => Some(json!(shift.drawer_model().as_wire())),
                "close_report" => Some(json!(shift.close_report().as_wire())),
                "drawer_day_end" => Some(json!(shift.drawer_day_end().as_wire())),
                "variance_reason_minor" => Some(json!(shift.variance_reason_minor())),
                "drawer_access" => Some(json!(shift.drawer_access().as_wire())),
                _ => None,
            }
        }
        PublishedSession::NODE => {
            let session: PublishedSession = serde_json::from_value(document).ok()?;
            match field {
                "idle_lock_seconds" => Some(json!(session.idle_lock_seconds())),
                // A node that sets no window leaves the edge on its deprecated local file and
                // then on this default, so the default is what a store with neither runs.
                "sign_in_idle_timeout_minutes" => Some(json!(
                    session
                        .sign_in_idle_timeout_minutes()
                        .unwrap_or(DEFAULT_SIGN_IN_IDLE_TIMEOUT_MINUTES)
                )),
                "lockout_attempts" => Some(json!(session.lockout_attempts())),
                "lockout_minutes" => Some(json!(session.lockout_minutes())),
                "pin_min_length" => Some(json!(session.pin_min_length())),
                _ => None,
            }
        }
        PublishedPermissions::NODE => {
            let permissions: PublishedPermissions = serde_json::from_value(document).ok()?;
            (field == "enforced").then(|| json!(permissions.enforced))
        }
        PublishedPrinting::NODE => {
            let printing: PublishedPrinting = serde_json::from_value(document).ok()?;
            match field {
                "receipt_language" => Some(json!(printing.receipt_language().as_wire())),
                "receipt_second_language" => {
                    Some(json!(printing.receipt_second_language().as_wire()))
                }
                "receipt_printed_on_settle" => Some(json!(printing.receipt_printed_on_settle())),
                "receipt_tax_components" => Some(json!(printing.receipt_tax_components())),
                // A node that sets no size leaves the edge on its deprecated local file and
                // then on this default, so the default is what a store with neither runs.
                "font_size_dots" => Some(json!(
                    printing.font_size_dots().unwrap_or(DEFAULT_FONT_SIZE_DOTS)
                )),
                _ => None,
            }
        }
        PublishedQr::NODE => qr_read_back(document, field),
        LocaleSettings::NODE => read_back_locale(field, document),
        PublishedTenderKeys::NODE => {
            let keys: PublishedTenderKeys = serde_json::from_value(document).ok()?;
            match field {
                "first_tip_percent" => Some(json!(keys.first_tip_percent())),
                "second_tip_percent" => Some(json!(keys.second_tip_percent())),
                "third_tip_percent" => Some(json!(keys.third_tip_percent())),
                "split_ways_max" => Some(json!(keys.split_ways_max())),
                _ => None,
            }
        }
        crate::order_channels::PublishedOrderChannels::NODE => {
            let node: crate::order_channels::PublishedOrderChannels =
                serde_json::from_value(document).ok()?;
            match field {
                "order_types" => serde_json::to_value(node.order_types()).ok(),
                "sources" => serde_json::to_value(node.sources).ok(),
                _ => None,
            }
        }
        PublishedCounter::NODE => read_back_counter(field, document),
        crate::wording::PublishedWording::NODE => read_back_wording(field, document),
        crate::tabs::PublishedTabs::NODE
        | crate::scan::PublishedScan::NODE
        | crate::weighing::PublishedWeighing::NODE
        | crate::kitchen::PublishedKitchen::NODE
        | crate::kiosk::PublishedKiosk::NODE => read_back_counter_tools(node, field, document),
        PublishedPackage::NODE => read_back_package(field, document),
        crate::menu_screen::PublishedMenuScreen::NODE => read_back_menu_screen(field, document),
        PublishedReceipt::NODE => read_back_receipt(field, document),
        PublishedBilling::NODE => read_back_billing(field, document),
        PublishedBackup::NODE => read_back_backup(field, document),
        PublishedConfigHistory::NODE => read_back_config_history(field, &document),
        crate::retention::PublishedRetention::NODE => read_back_retention(field, document),
        PublishedOrderRelay::NODE => read_back_order_relay(field, document),
        crate::archived_people::PublishedPeople::NODE => read_back_people(field, document),
        crate::einvoice::PublishedEInvoice::NODE => read_back_einvoice(field, document),
        crate::store_lan::PublishedStoreLanTls::NODE => read_back_store_lan(field, document),
        _ => None,
    }
}

/// [`read_back`] for the `menu_screen` node (ADR-0312): an absent category reads as `null`.
fn read_back_menu_screen(field: &str, document: Value) -> Option<Value> {
    let node: crate::menu_screen::PublishedMenuScreen = serde_json::from_value(document).ok()?;
    let id = |id: Option<crate::ids::DisplayCategoryId>| json!(id.map(|id| id.to_string()));
    match field {
        "default_category_id" => Some(id(node.default_category_id())),
        "favourites_category_id" => Some(id(node.favourites_category_id())),
        _ => None,
    }
}

/// [`read_back`] for the `billing` node: each field through its accessor, defaults applied.
fn read_back_billing(field: &str, document: Value) -> Option<Value> {
    let billing: PublishedBilling = serde_json::from_value(document).ok()?;
    match field {
        "settled_void_window" => Some(json!(billing.settled_void_window().as_wire())),
        "check_before_payment" => Some(json!(billing.check_before_payment())),
        "part_payments" => Some(json!(billing.part_payments())),
        "price_override_max_multiple" => Some(json!(billing.price_override_max_multiple())),
        "card_answer_wait_seconds" => Some(json!(billing.card_answer_wait_seconds())),
        "card_by_hand" => Some(json!(billing.card_by_hand().as_wire())),
        "card_confirm_approval" => Some(json!(billing.card_confirm_approval().as_wire())),
        "discount_entry" => Some(json!(billing.discount_entry().as_wire())),
        "discount_rate_rounding" => Some(json!(billing.discount_rate_rounding().as_wire())),
        _ => None,
    }
}

/// [`read_back`] for the `einvoice` node (ADR-0229): each field through its accessor.
fn read_back_einvoice(field: &str, document: Value) -> Option<Value> {
    let einvoice: crate::einvoice::PublishedEInvoice = serde_json::from_value(document).ok()?;
    match field {
        "issue_moment" => Some(json!(einvoice.issue_moment().as_wire())),
        "combo_rows" => Some(json!(einvoice.combo_rows().as_wire())),
        "delay_minutes" => Some(json!(einvoice.delay_minutes())),
        "batch_minute" => Some(json!(einvoice.batch_minute())),
        "symbol_allocation" => Some(json!(einvoice.symbol_allocation().as_wire())),
        "correction_kind" => Some(json!(einvoice.correction_kind().as_wire())),
        "invoiced_correction" => Some(json!(einvoice.invoiced_correction().as_wire())),
        "manager_correction_limit" => Some(json!(einvoice.manager_correction_limit())),
        "cancel_window_minutes" => Some(json!(einvoice.cancel_window_minutes())),
        "correction_reason_required" => Some(json!(einvoice.correction_reason_required())),
        "number_source" => Some(json!(einvoice.number_source().as_wire())),
        "buyer_erasure" => Some(json!(einvoice.buyer_erasure().as_wire())),
        _ => None,
    }
}

/// [`read_back`] for the `backup` node.
fn read_back_backup(field: &str, document: Value) -> Option<Value> {
    let backup: PublishedBackup = serde_json::from_value(document).ok()?;
    match field {
        // A node that sets no interval leaves the edge on its deprecated local file and then on
        // this default, so the default is what a store with neither runs.
        "interval_hours" => Some(json!(
            backup.interval_hours().unwrap_or(DEFAULT_INTERVAL_HOURS)
        )),
        _ => None,
    }
}

/// [`read_back`] for the `retention` node (ADR-0374): an unset figure reads as the default.
fn read_back_retention(field: &str, document: Value) -> Option<Value> {
    let node: crate::retention::PublishedRetention = serde_json::from_value(document).ok()?;
    let days = node.event_log_days();
    (field == "event_log_days")
        .then(|| json!(days.unwrap_or(crate::retention::DEFAULT_EVENT_LOG_DAYS)))
}

/// [`read_back`] for the `people` node (ADR-0362): no period reads as `0`, which is off.
fn read_back_people(field: &str, document: Value) -> Option<Value> {
    let node: crate::archived_people::PublishedPeople = serde_json::from_value(document).ok()?;
    (field == "archived_kept_days").then(|| json!(node.archived_kept_days().unwrap_or_default()))
}

/// [`read_back`] for the `store_lan` node: its one field, `mode`.
fn read_back_store_lan(field: &str, document: Value) -> Option<Value> {
    let node: crate::store_lan::PublishedStoreLanTls = serde_json::from_value(document).ok()?;
    (field == "mode").then(|| json!(node.mode().as_wire()))
}

/// [`read_back`] for the `order_relay` node (ADR-0377): an order that never expires reads as `0`.
fn read_back_order_relay(field: &str, document: Value) -> Option<Value> {
    let relay: PublishedOrderRelay = serde_json::from_value(document).ok()?;
    (field == "queued_order_expiry_secs")
        .then(|| json!(relay.queued_order_expiry_secs().unwrap_or(0)))
}

/// [`read_back`] for the `locale` node: an unset choice reads as its default.
fn read_back_locale(field: &str, document: Value) -> Option<Value> {
    let locale: LocaleSettings = serde_json::from_value(document).ok()?;
    match field {
        "tax_rounding" => Some(json!(locale.tax_rounding().as_wire())),
        "tax_point" => Some(json!(locale.tax_point().as_wire())),
        "combo_tax_mode" => Some(json!(locale.combo_tax_mode().as_wire())),
        "combo_component_void" => Some(json!(locale.combo_component_void().as_wire())),
        _ => None,
    }
}

/// [`read_back`] for the `config_history` node (ADR-0306): an unset figure reads as the default.
fn read_back_config_history(field: &str, document: &Value) -> Option<Value> {
    let node = PublishedConfigHistory::of(&json!({ PublishedConfigHistory::NODE: document }));
    match field {
        "versions_kept" => Some(json!(node.versions_kept())),
        _ => None,
    }
}

/// [`read_back`] for the `receipt` node (ADR-0207): no templates read as the empty set.
fn read_back_receipt(field: &str, document: Value) -> Option<Value> {
    let receipt: PublishedReceipt = serde_json::from_value(document).ok()?;
    match field {
        "templates" => serde_json::to_value(receipt.templates.unwrap_or_default()).ok(),
        "modifier_rows" => Some(json!(receipt.modifier_rows().as_wire())),
        "print_bindings" => serde_json::to_value(receipt.print_bindings).ok(),
        "document_templates" => serde_json::to_value(receipt.document_templates).ok(),
        _ => None,
    }
}

/// [`read_back`] for the `package` node (ADR-0189): an absent id reads as `null`.
/// What the edge reads back from the `tabs`, `scan`, `weighing`, `kitchen` and `kiosk` nodes
/// (ADR-0221, ADR-0222, ADR-0223, ADR-0364, ADR-0224).
fn read_back_counter_tools(node: &str, field: &str, document: Value) -> Option<Value> {
    if node == crate::tabs::PublishedTabs::NODE {
        let tabs: crate::tabs::PublishedTabs = serde_json::from_value(document).ok()?;
        return (field == "guest_label").then(|| json!(tabs.guest_label().as_wire()));
    }
    if node == crate::kiosk::PublishedKiosk::NODE {
        let kiosk: crate::kiosk::PublishedKiosk = serde_json::from_value(document).ok()?;
        return (field == "abandon_seconds").then(|| json!(kiosk.abandon_seconds()));
    }
    if node == crate::kitchen::PublishedKitchen::NODE {
        let kitchen: crate::kitchen::PublishedKitchen = serde_json::from_value(document).ok()?;
        return (field == "recall_seconds").then(|| json!(kitchen.recall_seconds()));
    }
    if node == crate::weighing::PublishedWeighing::NODE {
        let weighing: crate::weighing::PublishedWeighing = serde_json::from_value(document).ok()?;
        return match field {
            "manual_entry" => Some(json!(weighing.manual_entry())),
            "min_grams" => Some(json!(weighing.min_grams())),
            _ => None,
        };
    }
    let scan: crate::scan::PublishedScan = serde_json::from_value(document).ok()?;
    match field {
        "keystroke_window_ms" => Some(json!(scan.keystroke_window_ms())),
        "variable_measure_layout" => Some(json!(scan.variable_measure_layout().as_wire())),
        _ => None,
    }
}

fn read_back_package(field: &str, document: Value) -> Option<Value> {
    let package: PublishedPackage = serde_json::from_value(document).ok()?;
    let id = |id: Option<crate::ids::PackageVersionId>| json!(id.map(|id| id.to_string()));
    match field {
        "mode" => Some(json!(package.mode.known().as_wire())),
        "locked_version_id" => Some(id(package.locked_version_id)),
        "allowed_version_ids" => Some(json!(
            package
                .allowed_version_ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        )),
        "default_version_id" => Some(id(package.default_version_id)),
        "chosen_version_id" => Some(id(package.chosen_version_id)),
        _ => None,
    }
}

#[test]
fn every_value_reads_back_through_its_node() {
    for setting in register() {
        for value in samples(&setting) {
            assert_eq!(
                read_back(setting.node, setting.field, Some(&value)),
                Some(value.clone()),
                "{}: the edge does not read `{value}` as the register says",
                setting.key()
            );
        }
    }
}

#[test]
fn the_default_is_what_an_empty_node_reads_as() {
    for setting in register() {
        assert_eq!(
            read_back(setting.node, setting.field, None),
            Some(setting.default_value()),
            "{}: no reader for its node, or an empty node does not read as the default",
            setting.key()
        );
    }
}

#[test]
fn every_own_permission_names_a_setting_and_a_console_permission() {
    let keys: Vec<String> = register().iter().map(Setting::key).collect();
    for (setting, permission) in super::OWN_PERMISSIONS {
        assert!(
            keys.iter().any(|key| key == setting),
            "{setting} is not in the register"
        );
        assert!(
            permission.starts_with("console.") && *permission != "console.config.publish",
            "{setting}: {permission} is not a permission beyond console.config.publish"
        );
    }
    let bindings = register()
        .into_iter()
        .find(|setting| setting.key() == "receipt.print_bindings")
        .expect("in the register");
    assert_eq!(
        bindings.own_permission(),
        Some("console.print_bindings.manage")
    );
    let named = register()
        .into_iter()
        .find(|setting| setting.key() == "receipt.document_templates")
        .expect("in the register");
    assert_eq!(
        named.own_permission(),
        Some("console.print_templates.manage")
    );
    let templates = register()
        .into_iter()
        .find(|setting| setting.key() == "receipt.templates")
        .expect("in the register");
    assert_eq!(templates.own_permission(), None);
}

/// ADR-0374 decision 3: a number confirmed when lowered needs it for any smaller number, from the default
/// where a store runs none, and for nothing else.
#[test]
fn a_lowered_number_needs_confirming_whichever_it_is() {
    let register = register();
    let setting = register
        .iter()
        .find(|setting| setting.key() == "retention.event_log_days")
        .expect("in the register");
    for (before, after, lowers) in [
        (Some(120), Some(119), true),
        (Some(120), Some(120), false),
        (Some(120), Some(121), false),
        (None, Some(89), true),
        (None, Some(90), false),
        (Some(120), None, true),
        (Some(60), None, false),
        (None, None, false),
    ] {
        let (before, after) = (before.map(Value::from), after.map(Value::from));
        assert_eq!(
            setting.change_needs_confirming(before.as_ref(), after.as_ref()),
            lowers,
            "{before:?} to {after:?}"
        );
    }
    assert!(
        !setting.needs_confirming(&json!(30)),
        "no value of its own is confirmed"
    );
}
