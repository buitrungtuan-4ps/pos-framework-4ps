// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the settings catalogue tells the console about each kind, and the reason a write of a
//! value the kind does not take is refused with (ADR-0160 decision 9).
//!
//! The console draws its form from these fields and nothing else, so each kind is pinned: a
//! choice carries its values; a whole number its bounds and unit and no values; a switch
//! neither. A whole number and a switch are built here, as the register's own tests build
//! them, so these tests do not move when a register entry does.

use pos_proto::settings::{Setting, SettingScope, SettingShape, SettingUnit, register};
use serde_json::json;

use super::setting_refusal::setting_refusal_response;
use super::settings::catalogue::SettingCatalogueEntry;
use crate::settings::SettingRefusal;

fn entry(setting: &Setting) -> serde_json::Value {
    serde_json::to_value(SettingCatalogueEntry::of(setting)).expect("an entry serialises")
}

fn wait_seconds() -> Setting {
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
        scopes: &[SettingScope::Store],
        since: "0.15.0",
        confirm: None,
        summary: "How long to wait.",
    }
}

fn print_on_settle() -> Setting {
    Setting {
        node: "example",
        field: "print_on_settle",
        shape: SettingShape::Bool {
            default: true,
            preset: None,
        },
        scopes: &[SettingScope::Tenant, SettingScope::Store],
        since: "0.15.0",
        confirm: None,
        summary: "Whether to print.",
    }
}

/// The status and the `details` the console reads when `setting` refuses `value`.
async fn refused(setting: &Setting, value: &serde_json::Value) -> (u16, serde_json::Value) {
    let refusal = setting
        .check(value)
        .expect_err("the setting refuses the value");
    let response = setting_refusal_response(&SettingRefusal::ValueNotAllowed {
        setting_key: setting.key(),
        allowed: setting.takes(),
        refusal,
    });
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("collect the refusal");
    let body: serde_json::Value = serde_json::from_slice(&bytes).expect("a JSON envelope");
    (status, body["error"]["details"].clone())
}

#[tokio::test]
async fn each_wrong_value_is_refused_with_the_reason_the_console_explains() {
    let at_fault = |reason: &str| json!([{ "field": "value", "reason": reason }]);
    let seconds = wait_seconds();
    assert_eq!(
        refused(&seconds, &json!(3601)).await,
        (400, at_fault("OUT_OF_RANGE"))
    );
    assert_eq!(
        refused(&seconds, &json!(-1)).await,
        (400, at_fault("OUT_OF_RANGE"))
    );
    for not_whole in [json!(120.5), json!("120"), json!(true)] {
        assert_eq!(
            refused(&seconds, &not_whole).await,
            (400, at_fault("INVALID_VALUE")),
            "{not_whole} is not a whole number"
        );
    }
    for not_a_switch in [json!("true"), json!(1)] {
        assert_eq!(
            refused(&print_on_settle(), &not_a_switch).await,
            (400, at_fault("INVALID_VALUE")),
            "{not_a_switch} is not true or false"
        );
    }
}

#[test]
fn a_choice_lists_its_values_and_no_bounds() {
    let shift = register()
        .into_iter()
        .find(|setting| setting.key() == "shift.no_shift_selling")
        .expect("the register has the shift setting");
    let shown = entry(&shift);
    assert_eq!(shown["kind"], "SETTING_KIND_CHOICE");
    assert_eq!(
        shown["values"],
        json!(["NO_SHIFT_SELLING_ALLOW", "NO_SHIFT_SELLING_REFUSE"])
    );
    assert_eq!(shown["default"], "NO_SHIFT_SELLING_ALLOW");
    assert_eq!(shown["preset"], "NO_SHIFT_SELLING_REFUSE");
    for absent in ["min", "max", "unit"] {
        assert!(
            shown.get(absent).is_none(),
            "a choice carries no `{absent}`"
        );
    }
}

#[test]
fn a_whole_number_carries_its_bounds_and_unit_and_numbers_for_its_default_and_preset() {
    assert_eq!(
        entry(&wait_seconds()),
        json!({
            "setting_key": "example.wait_seconds",
            "node": "example",
            "field": "wait_seconds",
            "kind": "SETTING_KIND_INT",
            "min": 0,
            "max": 3600,
            "unit": "SETTING_UNIT_SECONDS",
            "default": 0,
            "preset": 120,
            "scopes": ["SETTING_SCOPE_STORE"],
            "since": "0.15.0",
        })
    );
}

#[test]
fn a_switch_carries_booleans_and_nothing_to_choose_from() {
    assert_eq!(
        entry(&print_on_settle()),
        json!({
            "setting_key": "example.print_on_settle",
            "node": "example",
            "field": "print_on_settle",
            "kind": "SETTING_KIND_BOOL",
            "default": true,
            "scopes": ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
            "since": "0.15.0",
        })
    );
}
