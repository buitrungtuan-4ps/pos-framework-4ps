// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A menu that uses option links is not sent to a store whose edge cannot read them
//! ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 12), the rule package pins follow
//! ([ADR-0189](../../../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 5).
//!
//! An older edge ignores a group's `options`, so it would charge each option at its own item's
//! price, and an entry's `availability` (ADR-0292 decision 3), so it would sell an item outside its
//! windows, and a book's `price_lists` (ADR-0300), so it would charge a vendor's order the channel's
//! price; a store that has not reported a release that reads them keeps its last menu instead.

use axum::response::Response;
use pos_cloud_api::response::api_error;
use pos_cloud_config::package_pin::{StoreReleases, release_at_least};
use pos_proto::ErrorStatus;
use pos_proto::ids::{StoreId, TenantId};

/// The first release whose edge prices and checks option links. A fact about the code, like the
/// protocol version: it moves only if the edge that reads them ships in a later release.
pub const OPTION_LINKS_MIN_EDGE_RELEASE: &str = "0.15.0";

/// The keys a compiled book carries only when it uses option links: each is left out of the
/// document at its default.
const OPTION_LINK_KEYS: [&str; 12] = [
    "options",
    "pricing_mode",
    "split",
    "kitchen_only",
    "standalone",
    "modifier_assignments",
    // An entry's sale windows (ADR-0292 decision 3): an older edge would sell outside them.
    "availability",
    // A combo (ADR-0295): an older edge would sell it at its price as one item, with no split, no
    // per-component tax and no void rule. A store whose locale sets a non-default combo setting
    // is held by the setting's own release gate (ADR-0160 decision 5).
    "kind",
    "combo_tax_mode",
    "combo_component_void",
    "allocation_weights",
    // A price list's catalog (ADR-0300 decision 7): an older edge would charge a vendor's order
    // the channel's price.
    "price_lists",
];

/// Whether the compiled `menu` node uses any option link.
#[must_use]
pub fn uses_option_links(book: &serde_json::Value) -> bool {
    match book {
        serde_json::Value::Object(fields) => fields.iter().any(|(key, value)| {
            OPTION_LINK_KEYS.contains(&key.as_str()) || uses_option_links(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(uses_option_links),
        _ => false,
    }
}

/// The `409` when `store_id` has not reported a release that reads option links, or `None` when the
/// menu may go to it.
pub async fn option_links_refusal<R: StoreReleases>(
    releases: &R,
    tenant_id: TenantId,
    store_id: StoreId,
) -> Option<Response> {
    let installed = match releases.installed_release(tenant_id, store_id).await {
        Ok(installed) => installed,
        Err(error) => {
            tracing::warn!(%error, "could not read a store's release for the option-link gate");
            None
        }
    };
    if release_at_least(installed.as_deref(), OPTION_LINKS_MIN_EDGE_RELEASE) {
        return None;
    }
    Some(api_error(
        ErrorStatus::FailedPrecondition,
        format!(
            "store {store_id} runs {}, and this menu uses option prices, per-item rules or combos \
             that need release {OPTION_LINKS_MIN_EDGE_RELEASE} or later: update the store first",
            installed.as_deref().unwrap_or("an unreported release")
        ),
    ))
}

/// The `409` for `nodes` (one publish's `menu` and `layout`) at `store_id`, or `None` when its menu
/// uses no option link or the store reads them.
pub async fn menu_nodes_refusal<R: StoreReleases>(
    releases: &R,
    tenant_id: TenantId,
    store_id: StoreId,
    nodes: &[(String, serde_json::Value)],
) -> Option<Response> {
    let uses = nodes
        .iter()
        .any(|(key, value)| key == "menu" && uses_option_links(value));
    if !uses {
        return None;
    }
    option_links_refusal(releases, tenant_id, store_id).await
}

#[cfg(test)]
mod tests {
    use super::uses_option_links;

    #[test]
    fn a_book_uses_option_links_exactly_when_one_of_their_keys_is_present() {
        let legacy = serde_json::json!({ "catalogs": [{ "catalog": { "items": [
            { "menu_item_id": "x", "modifier_group_ids": ["g"] }
        ], "modifier_groups": [{ "member_menu_item_ids": ["y"] }] } }] });
        assert!(!uses_option_links(&legacy));
        let linked = serde_json::json!({ "catalogs": [{ "catalog": { "modifier_groups": [
            { "member_menu_item_ids": ["y"], "options": [] }
        ] } }] });
        assert!(uses_option_links(&linked));
        let windowed = serde_json::json!({ "catalogs": [{ "catalog": { "items": [
            { "menu_item_id": "x", "availability": [
                { "days": 31, "start_minute": 360, "end_minute": 660 }
            ] }
        ] } }] });
        assert!(
            uses_option_links(&windowed),
            "an older edge would sell outside the windows"
        );
        let combo = serde_json::json!({ "catalogs": [{ "catalog": { "items": [
            { "menu_item_id": "x", "kind": "ITEM_KIND_COMBO" }
        ] } }] });
        assert!(
            uses_option_links(&combo),
            "an older edge would not split a combo"
        );
        let listed = serde_json::json!({ "channels": [], "price_lists": [
            { "sales_channel": "SALES_CHANNEL_DELIVERY", "price_list_code": "APP_A",
              "catalog": { "items": [] } }
        ] });
        assert!(
            uses_option_links(&listed),
            "an older edge would charge the channel's price"
        );
    }
}
