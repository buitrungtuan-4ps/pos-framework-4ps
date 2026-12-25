// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The request bodies the catalog authoring routes take.

use serde::Deserialize;

use std::collections::BTreeMap;

use pos_proto::campaign::PublishedSchedule;
use pos_proto::locale::{ComboComponentVoid, ComboTaxMode};
use pos_proto::menu::{GroupPricingMode, ItemKind};
use pos_proto::wire_enum::Open;

use crate::catalog::{ChannelPrice, GroupAssignment, GroupOption, ListPrice};

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateItemRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    /// Per-locale names keyed by locale code (ADR-0074). Optional and additive; `name` is the
    /// always-present fallback.
    #[serde(default)]
    pub(super) name_translations: BTreeMap<String, String>,
    pub(super) tax_class_id: String,
    #[serde(default)]
    pub(super) item_category_id: Option<String>,
    #[serde(default)]
    pub(super) item_subcategory_id: Option<String>,
    /// The course this item goes out on (ADR-0130). Absent leaves it on none, which is every item
    /// in every store today.
    #[serde(default)]
    pub(super) course_id: Option<String>,
    /// The item's photo — a media id (ADR-0075), or absent/empty for none.
    #[serde(default)]
    pub(super) image_ref: Option<String>,
    /// Its barcodes, PLU and open price (ADR-0222), each checked at the write. Absent keeps what the
    /// item carries, so a console that predates them does not wipe them.
    #[serde(default)]
    pub(super) codes: Option<pos_proto::item_codes::ItemCodes>,
    /// `ITEM_KIND_COMBO` for a combo (ADR-0295); absent keeps what the item carries.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub(super) kind: Option<Open<ItemKind>>,
    /// The combo's own `COMBO_TAX_MODE_*`; absent keeps it, `*_UNSPECIFIED` clears it.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub(super) combo_tax_mode: Option<Open<ComboTaxMode>>,
    /// The combo's own `COMBO_COMPONENT_VOID_*`; absent keeps it, `*_UNSPECIFIED` clears it.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub(super) combo_component_void: Option<Open<ComboComponentVoid>>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateItemRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    /// Per-locale names keyed by locale code (ADR-0074). Optional and additive; `name` is the
    /// always-present fallback.
    #[serde(default)]
    pub(super) name_translations: BTreeMap<String, String>,
    pub(super) tax_class_id: String,
    #[serde(default)]
    pub(super) item_category_id: Option<String>,
    #[serde(default)]
    pub(super) item_subcategory_id: Option<String>,
    /// The course this item goes out on (ADR-0130). Absent leaves it on none, which is every item
    /// in every store today.
    #[serde(default)]
    pub(super) course_id: Option<String>,
    /// The item's photo — a media id (ADR-0075), or absent/empty for none.
    #[serde(default)]
    pub(super) image_ref: Option<String>,
    /// Its barcodes, PLU and open price (ADR-0222), each checked at the write. Absent keeps what the
    /// item carries, so a console that predates them does not wipe them.
    #[serde(default)]
    pub(super) codes: Option<pos_proto::item_codes::ItemCodes>,
    /// `ITEM_KIND_COMBO` for a combo (ADR-0295); absent keeps what the item carries.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub(super) kind: Option<Open<ItemKind>>,
    /// The combo's own `COMBO_TAX_MODE_*`; absent keeps it, `*_UNSPECIFIED` clears it.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub(super) combo_tax_mode: Option<Open<ComboTaxMode>>,
    /// The combo's own `COMBO_COMPONENT_VOID_*`; absent keeps it, `*_UNSPECIFIED` clears it.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub(super) combo_component_void: Option<Open<ComboComponentVoid>>,
    pub(super) status: String,
}

/// Drops empty-key or empty-value entries from an authored per-locale name map and trims both sides,
/// so a blank row a form left behind never becomes a `""` translation the edge would show in place of
/// the default name (ADR-0074).
#[must_use]
pub fn clean_name_translations(raw: BTreeMap<String, String>) -> BTreeMap<String, String> {
    raw.into_iter()
        .filter_map(|(locale, name)| {
            let locale = locale.trim().to_owned();
            let name = name.trim().to_owned();
            (!locale.is_empty() && !name.is_empty()).then_some((locale, name))
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateTaxClassRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateTaxClassRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    pub(super) status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateItemCategoryRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateItemCategoryRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    pub(super) status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateItemSubcategoryRequest {
    pub(super) tenant_id: String,
    pub(super) item_category_id: String,
    pub(super) name: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateItemSubcategoryRequest {
    pub(super) tenant_id: String,
    pub(super) item_category_id: String,
    pub(super) name: String,
    pub(super) status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateDisplayCategoryRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    /// The display category this one sits under; absent for a top-level one (ADR-0288).
    #[serde(default)]
    pub(super) parent_display_category_id: Option<String>,
    /// Where it sits among its siblings, ascending (ADR-0312 decision 1). Absent is `0` on a
    /// create, and keeps the stored order on an update.
    #[serde(default)]
    pub(super) sort: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateDisplayCategoryRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    pub(super) status: String,
    /// The display category this one sits under; absent for a top-level one (ADR-0288).
    #[serde(default)]
    pub(super) parent_display_category_id: Option<String>,
    /// Where it sits among its siblings, ascending (ADR-0312 decision 1). Absent is `0` on a
    /// create, and keeps the stored order on an update.
    #[serde(default)]
    pub(super) sort: Option<i32>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateDisplaySubcategoryRequest {
    pub(super) tenant_id: String,
    pub(super) display_category_id: String,
    pub(super) name: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateDisplaySubcategoryRequest {
    pub(super) tenant_id: String,
    pub(super) display_category_id: String,
    pub(super) name: String,
    pub(super) status: String,
}

/// A `POST /admin/catalog/layout-buttons` body: a button's presentation plus the `(channel, item)`
/// slot it goes in, which the collection URI has no room for and the `PUT` takes from its path.
///
/// The identity fields are spelled out here rather than `#[serde(flatten)]`-ing the update body:
/// flatten pulls in serde's buffering `Content` enum, whose `f32`/`f64` variants `clippy.toml` bans
/// outright (`docs/adr/0013`: money is never a float). `into_write` keeps the two shapes from
/// drifting instead.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateLayoutButtonRequest {
    pub(super) sales_channel: String,
    pub(super) menu_item_id: String,
    tenant_id: String,
    display_category_id: String,
    #[serde(default)]
    display_subcategory_id: Option<String>,
    label: String,
    #[serde(default)]
    grid_column: Option<u16>,
    #[serde(default)]
    grid_row: Option<u16>,
    #[serde(default)]
    sort: i32,
}

impl CreateLayoutButtonRequest {
    /// The presentation half, as the shared builder takes it.
    pub(super) fn into_write(self) -> SetLayoutButtonRequest {
        SetLayoutButtonRequest {
            tenant_id: self.tenant_id,
            display_category_id: self.display_category_id,
            display_subcategory_id: self.display_subcategory_id,
            label: self.label,
            grid_column: self.grid_column,
            grid_row: self.grid_row,
            sort: self.sort,
        }
    }
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SetLayoutButtonRequest {
    pub(super) tenant_id: String,
    pub(super) display_category_id: String,
    #[serde(default)]
    pub(super) display_subcategory_id: Option<String>,
    pub(super) label: String,
    #[serde(default)]
    pub(super) grid_column: Option<u16>,
    #[serde(default)]
    pub(super) grid_row: Option<u16>,
    #[serde(default)]
    pub(super) sort: i32,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateModifierGroupRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    #[serde(default)]
    pub(super) min_select: u16,
    #[serde(default)]
    pub(super) max_select: u16,
    #[serde(default)]
    pub(super) member_item_ids: Vec<String>,
    #[serde(default)]
    pub(super) attached_item_ids: Vec<String>,
    /// How the group's choices add up (ADR-0291); absent keeps what the group had.
    #[serde(default)]
    #[schema(nullable = false, value_type = Option<String>)]
    pub(super) pricing_mode: Option<Open<GroupPricingMode>>,
    /// Each choice is 1/N of one item (half-and-half).
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) split: Option<bool>,
    /// Preset notes, printed for the kitchen only.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) kitchen_only: Option<bool>,
    /// The group's name per locale.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) name_translations: Option<BTreeMap<String, String>>,
    /// The options, replacing `member_item_ids` when present.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) options: Option<Vec<GroupOption>>,
    /// The item attachments with their overrides, replacing `attached_item_ids` when present.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) assignments: Option<Vec<GroupAssignment>>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateModifierGroupRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    #[serde(default)]
    pub(super) min_select: u16,
    #[serde(default)]
    pub(super) max_select: u16,
    #[serde(default)]
    pub(super) member_item_ids: Vec<String>,
    #[serde(default)]
    pub(super) attached_item_ids: Vec<String>,
    /// How the group's choices add up (ADR-0291); absent keeps what the group had.
    #[serde(default)]
    #[schema(nullable = false, value_type = Option<String>)]
    pub(super) pricing_mode: Option<Open<GroupPricingMode>>,
    /// Each choice is 1/N of one item (half-and-half).
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) split: Option<bool>,
    /// Preset notes, printed for the kitchen only.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) kitchen_only: Option<bool>,
    /// The group's name per locale.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) name_translations: Option<BTreeMap<String, String>>,
    /// The options, replacing `member_item_ids` when present.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) options: Option<Vec<GroupOption>>,
    /// The item attachments with their overrides, replacing `attached_item_ids` when present.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) assignments: Option<Vec<GroupAssignment>>,
    pub(super) status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateMenuRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    pub(super) parent_menu_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateMenuRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    pub(super) parent_menu_id: Option<String>,
    pub(super) status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateMenuSectionRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    #[serde(default)]
    pub(super) sort: i32,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct UpdateMenuSectionRequest {
    pub(super) tenant_id: String,
    pub(super) name: String,
    #[serde(default)]
    pub(super) sort: i32,
    pub(super) status: String,
}

/// A `POST /admin/catalog/menus/{menu_id}/placements` body: a placement plus the `(menu, item)` pair
/// it is keyed by. The menu is also in the path; both are read from the body so this route and the
/// `PUT` share one builder.
///
/// Flat rather than `#[serde(flatten)]` for the same reason as [`CreateLayoutButtonRequest`].
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreatePlacementRequest {
    pub(super) menu_id: String,
    pub(super) menu_item_id: String,
    tenant_id: String,
    #[serde(default)]
    menu_section_id: Option<String>,
    prices: Vec<ChannelPrice>,
    available: bool,
    /// The weekly windows the item is sold in (ADR-0292 decision 3); absent or empty is always.
    #[serde(default)]
    #[schema(nullable = false)]
    availability: Option<Vec<PublishedSchedule>>,
    /// The item's prices typed for price lists (ADR-0302 decision 1); absent or empty is none.
    #[serde(default)]
    #[schema(nullable = false)]
    list_prices: Option<Vec<ListPrice>>,
}

impl CreatePlacementRequest {
    /// The placement half, as the shared builder takes it.
    pub(super) fn into_write(self) -> SetPlacementRequest {
        SetPlacementRequest {
            tenant_id: self.tenant_id,
            menu_section_id: self.menu_section_id,
            prices: self.prices,
            available: self.available,
            availability: self.availability,
            list_prices: self.list_prices,
        }
    }
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SetPlacementRequest {
    pub(super) tenant_id: String,
    #[serde(default)]
    pub(super) menu_section_id: Option<String>,
    pub(super) prices: Vec<ChannelPrice>,
    pub(super) available: bool,
    /// The weekly windows the item is sold in (ADR-0292 decision 3): each `days` (a weekday mask,
    /// Monday = bit 0, 1–127), `start_minute` and `end_minute` (local minutes 0–1439, half-open,
    /// wrapping past midnight when the end is earlier), at most 14. Empty is always; absent on an
    /// update keeps what the placement had.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) availability: Option<Vec<PublishedSchedule>>,
    /// The item's prices typed for price lists (ADR-0302 decision 1): each `sales_channel`,
    /// `price_list_code` and `unit_price` (zero or more), one per (channel, list), at most 16. The
    /// per-item override on its list; absent on an update keeps what the placement had.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) list_prices: Option<Vec<ListPrice>>,
}

/// The ADR-0291 fields of a create or an update, as one value.
macro_rules! link_fields_of {
    ($request:expr) => {
        super::modifier_group_fields::LinkFields {
            pricing_mode: $request.pricing_mode,
            split: $request.split,
            kitchen_only: $request.kitchen_only,
            name_translations: $request.name_translations,
            options: $request.options,
            assignments: $request.assignments,
        }
    };
}

impl CreateModifierGroupRequest {
    /// Its ADR-0291 fields.
    pub(super) fn link_fields(self) -> super::modifier_group_fields::LinkFields {
        link_fields_of!(self)
    }
}

impl UpdateModifierGroupRequest {
    /// Its ADR-0291 fields.
    pub(super) fn link_fields(self) -> super::modifier_group_fields::LinkFields {
        link_fields_of!(self)
    }
}

/// The combo fields of an item write, as [`super::item_combo::checked_extras`] takes them.
macro_rules! combo_fields {
    ($request:ty) => {
        impl $request {
            pub(super) fn combo(&self) -> super::item_combo::ItemComboRequest {
                super::item_combo::ItemComboRequest {
                    kind: self.kind.clone(),
                    combo_tax_mode: self.combo_tax_mode.clone(),
                    combo_component_void: self.combo_component_void.clone(),
                }
            }
        }
    };
}
combo_fields!(CreateItemRequest);
combo_fields!(UpdateItemRequest);
