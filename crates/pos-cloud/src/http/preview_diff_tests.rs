// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The pure dry-run behind the campaigns-publish preview ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md)),
//! covered directly since it, not the thin route around it, holds the logic worth pinning.
use super::preview_config_node;
use crate::config_tree::{ConfigTreeState, PublishedVersion};
use pos_proto::ids::ConfigVersionId;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

fn version(raw: &str) -> ConfigVersionId {
    ConfigVersionId::new(raw.parse::<Ulid>().expect("a valid test ULID"))
}

/// A store whose Store layer already carries a `tax` node and an old `campaigns` node, with a
/// single published version whose effective document is that Store layer composed alone.
fn state_with(store_layer: Value) -> ConfigTreeState {
    let empty = || Value::Object(serde_json::Map::new());
    ConfigTreeState {
        layers: [empty(), empty(), store_layer.clone(), empty()],
        history: vec![PublishedVersion {
            id: version("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            nodes: store_layer
                .as_object()
                .map(|map| map.keys().cloned().collect())
                .unwrap_or_default(),
            effective: store_layer,
            automatic: false,
        }],
        k: 8,
    }
}

/// The node keys a publish names, as `publish_config_nodes_with` computes them.
fn publishing(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_menu_is_refused_to_a_store_with_no_tax_table_and_the_refusal_says_which() {
    // Finding F7: the batch path skipped this store; the single-store path published happily
    // and produced a shop that raises TaxRateNotConfigured at the payment screen.
    let before = json!({"locale": {"currency": "VND"}});
    let refusal = super::check_prerequisites(&before, &publishing(&["menu"]))
        .expect_err("a menu with no tax table is refused");
    assert_eq!(
        refusal.status(),
        axum::http::StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[test]
fn a_menu_publishes_when_the_prerequisites_are_inherited_rather_than_store_level() {
    // The check reads the effective document, so a tax node from the tenant layer counts. It
    // has to: refusing it would be refusing a store that is correctly configured.
    let before = json!({"locale": {"currency": "VND"}, "tax": {"rates": []}});
    super::check_prerequisites(&before, &publishing(&["menu"]))
        .expect("the inherited nodes satisfy the rule");
}

#[test]
fn a_publish_that_writes_its_own_prerequisite_in_the_same_call_is_not_refused() {
    super::check_prerequisites(&json!({}), &publishing(&["menu", "tax", "locale"]))
        .expect("one call writing all three is one call, not three out of order");
}

#[test]
fn a_node_with_no_prerequisites_is_never_refused_even_on_an_empty_store() {
    super::check_prerequisites(&json!({}), &publishing(&["locale"])).expect("locale needs nothing");
    super::check_prerequisites(&json!({}), &publishing(&["tax"])).expect("nor does tax");
}

#[test]
fn a_null_prerequisite_counts_as_absent() {
    // A node explicitly set to null is a node the store does not have; treating the key's
    // presence as enough would pass a menu whose tax table is the word "null".
    let before = json!({"locale": {"currency": "VND"}, "tax": Value::Null});
    super::check_prerequisites(&before, &publishing(&["menu"]))
        .expect_err("a null tax node is no tax node");
}

#[test]
fn a_locale_that_carries_only_its_settings_is_not_the_locale_a_menu_needs() {
    // ADR-0160: a tenant's tax rounding reaches the Tenant layer of every store it covers,
    // including one whose locale was never published. That store still has no locale.
    let setting = json!({"tax_rounding": "TAX_ROUNDING_DOWN"});
    let before = json!({"locale": setting, "tax": {"rates": []}});
    super::check_prerequisites(&before, &publishing(&["menu"]))
        .expect_err("a setting alone is no locale");
    let before = json!({
        "locale": {"currency": "VND", "tax_rounding": "TAX_ROUNDING_DOWN"},
        "tax": {"rates": []},
    });
    super::check_prerequisites(&before, &publishing(&["menu"]))
        .expect("a published locale with the setting beside it");
}

#[test]
fn a_backup_node_of_settings_alone_is_a_settings_only_node() {
    // ADR-0160 decision 6: the settings compile writes `backup.interval_hours` on the Tenant
    // layer of every store it reaches, and the node holds nothing else, so the publish check
    // treats it as it treats a `locale` holding only its tax rounding.
    assert!(super::only_settings(
        "backup",
        &json!({"interval_hours": 6})
    ));
    assert!(!super::only_settings(
        "backup",
        &json!({"interval_hours": 6, "destination": "elsewhere"})
    ));
    assert!(
        !crate::config_tree::NODE_PREREQUISITES
            .iter()
            .any(|(_, needs)| needs.contains(&"backup")),
        "and no node waits on it"
    );
}

#[test]
fn nothing_waits_on_the_tender_keys_node() {
    // ADR-0160: the node holds settings and nothing else, which the rule above counts as no node.
    assert!(
        !crate::config_tree::NODE_PREREQUISITES
            .iter()
            .any(|(_, needs)| needs.contains(&"tender_keys"))
    );
}

#[test]
fn nothing_waits_on_the_counter_node() {
    // ADR-0160: the walk-in channel's node holds settings and nothing else, as `tender_keys` does.
    assert!(
        !crate::config_tree::NODE_PREREQUISITES
            .iter()
            .any(|(_, needs)| needs.contains(&"counter"))
    );
}

#[test]
fn a_changed_node_diffs_to_only_that_node_and_leaves_the_others_alone() {
    let state = state_with(json!({
        "tax": {"rate": 8},
        "campaigns": {"campaigns": [{"id": "old"}]},
    }));
    let candidate = json!({"campaigns": [{"id": "new"}]});

    let preview =
        preview_config_node(Some(&state), "campaigns", candidate).expect("the candidate validates");

    assert!(!preview.unchanged);
    assert_eq!(
        preview.from_version_id.as_deref(),
        Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
    );
    // Only the campaigns node moves; `tax` never appears in the patch.
    assert_eq!(
        preview.diff,
        json!({"campaigns": {"campaigns": [{"id": "new"}]}}),
        "the patch replaces just the campaigns node",
    );
}

#[test]
fn republishing_the_same_node_is_an_empty_patch() {
    let node = json!({"campaigns": [{"id": "keep"}]});
    let state = state_with(json!({"campaigns": node}));

    let preview =
        preview_config_node(Some(&state), "campaigns", node).expect("the candidate validates");

    assert!(preview.unchanged);
    assert_eq!(preview.diff, json!({}), "nothing to publish");
}

#[test]
fn a_store_with_no_tree_yet_previews_the_whole_node_as_new() {
    let candidate = json!({"campaigns": [{"id": "first"}]});

    let preview =
        preview_config_node(None, "campaigns", candidate).expect("the candidate validates");

    assert!(!preview.unchanged);
    assert!(
        preview.from_version_id.is_none(),
        "no version to diff against yet",
    );
    assert_eq!(
        preview.diff,
        json!({"campaigns": {"campaigns": [{"id": "first"}]}}),
    );
}

#[test]
fn a_candidate_that_would_not_validate_reports_the_publish_time_violations() {
    // Two mutually exclusive capability flags — the same conflict a real publish rejects (§10).
    let candidate = json!(true);
    let state = state_with(json!({
        "pay_first_enabled": true,
        "tables_enabled": true,
    }));

    let violations = preview_config_node(Some(&state), "unrelated", candidate)
        .expect_err("the composed document must fail validation");
    assert!(
        violations
            .iter()
            .any(|v| v.contains("pay_first_enabled") && v.contains("tables_enabled")),
        "the preview surfaces the real conflict: {violations:?}",
    );
}
