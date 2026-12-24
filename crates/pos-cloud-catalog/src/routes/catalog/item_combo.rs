// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! An item's kind and its combo overrides, checked at the write
//! ([ADR-0295](../../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decisions 3 and 9). A field the request leaves out keeps what the item carries, so a console that
//! predates combos does not turn one back into a standard item.

use axum::response::Response;
use pos_cloud_api::refusal::{accepted_tokens, enum_refusal};
use pos_cloud_api::response::api_error_with_details;
use pos_proto::ErrorStatus;
use pos_proto::ids::{MenuItemId, TenantId};
use pos_proto::locale::{ComboComponentVoid, ComboTaxMode};
use pos_proto::menu::ItemKind;
use pos_proto::wire_enum::Open;

use pos_proto::item_codes::ItemCodes;

use super::catalog_error_response;
use super::item_codes::checked_codes;
use crate::catalog::{CatalogStore, ItemCombo};

/// The combo fields of an item write, each optional: absent keeps the item's own (none, for a new
/// item); `*_UNSPECIFIED` clears an override.
#[derive(Debug, Clone, Default)]
pub(super) struct ItemComboRequest {
    /// `ITEM_KIND_COMBO` or `ITEM_KIND_UNSPECIFIED` (a standard item).
    pub(super) kind: Option<Open<ItemKind>>,
    /// The combo's own `COMBO_TAX_MODE_*`.
    pub(super) combo_tax_mode: Option<Open<ComboTaxMode>>,
    /// The combo's own `COMBO_COMPONENT_VOID_*`.
    pub(super) combo_component_void: Option<Open<ComboComponentVoid>>,
}

/// The codes ([`checked_codes`]) and the combo fields ([`checked_combo`]) `item` (no id yet, for a
/// new one; and its name) is to carry.
///
/// # Errors
///
/// Either check's refusal.
pub(super) async fn checked_extras<Cat: CatalogStore>(
    catalog: &Cat,
    tenant_id: TenantId,
    item: (Option<MenuItemId>, &str),
    requested: (Option<ItemCodes>, ItemComboRequest),
) -> Result<(ItemCodes, ItemCombo), Response> {
    let codes = checked_codes(catalog, tenant_id, item, requested.0).await?;
    let combo = checked_combo(catalog, tenant_id, item.0, requested.1).await?;
    Ok((codes, combo))
}

/// What `item` (no id yet, for a new one) is to carry: each field the request names, the rest as
/// the item has them.
///
/// # Errors
///
/// `400` naming a field whose value this release does not know, `422` naming an override on an
/// item that is not a combo, or the store's own failure.
async fn checked_combo<Cat: CatalogStore>(
    catalog: &Cat,
    tenant_id: TenantId,
    item: Option<MenuItemId>,
    requested: ItemComboRequest,
) -> Result<ItemCombo, Response> {
    let complete = requested.kind.is_some()
        && requested.combo_tax_mode.is_some()
        && requested.combo_component_void.is_some();
    let stored = match item {
        Some(menu_item_id) if !complete => catalog
            .list_items(tenant_id)
            .await
            .map_err(|error| catalog_error_response(&error))?
            .into_iter()
            .find(|stored| stored.record.menu_item_id == menu_item_id)
            .map(|stored| stored.record.combo)
            .unwrap_or_default(),
        _ => ItemCombo::default(),
    };
    let combo = ItemCombo {
        kind: requested.kind.unwrap_or(stored.kind),
        combo_tax_mode: requested.combo_tax_mode.unwrap_or(stored.combo_tax_mode),
        combo_component_void: requested
            .combo_component_void
            .unwrap_or(stored.combo_component_void),
    };
    if combo.kind.is_unrecognised() {
        return Err(enum_refusal("kind", accepted_tokens::<ItemKind>()));
    }
    if combo.combo_tax_mode.is_unrecognised() {
        return Err(enum_refusal(
            "combo_tax_mode",
            accepted_tokens::<ComboTaxMode>(),
        ));
    }
    if combo.combo_component_void.is_unrecognised() {
        return Err(enum_refusal(
            "combo_component_void",
            accepted_tokens::<ComboComponentVoid>(),
        ));
    }
    if let Some(field) = combo.fault() {
        return Err(api_error_with_details(
            ErrorStatus::Unprocessable,
            format!("{field} is set only on a combo: set kind to ITEM_KIND_COMBO or clear it"),
            &[(field, "COMBO_OVERRIDE_WITHOUT_COMBO")],
        ));
    }
    Ok(combo)
}
