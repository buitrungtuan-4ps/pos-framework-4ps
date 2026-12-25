// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The catalog's rows from `store-postgres` converted to the `CatalogStore` domain, and the
//! `CatalogStore` impl over them (`store`).

use std::collections::BTreeMap;

use store_postgres::{
    CatalogCourseRow, CatalogGroupAssignmentRow, CatalogGroupOptionRow, CatalogItemRow,
    CatalogLayoutButtonRow, CatalogMenuRow, CatalogMenuSectionRow, CatalogModifierGroupRow,
    CatalogPlacementRow, CatalogPriceRuleRow, CatalogTaxClassRow, CatalogTaxonomyRow,
};

use pos_proto::campaign::PublishedSchedule;
use pos_proto::display::GridPosition;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::{CourseId, DisplayCategoryId, DisplaySubcategoryId, MenuItemId, TaxClassId};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use crate::catalog::{
    CatalogItem, CatalogStoreError, ChannelPrice, Course, DisplayCategory, DisplaySubcategory,
    GroupAssignment, GroupOption, ItemCategory, ItemCategoryId, ItemCombo, ItemSubcategory,
    ItemSubcategoryId, LayoutButton, ListPrice, Menu, MenuId, MenuPlacement, MenuPriceRule,
    MenuSection, MenuSectionId, ModifierGroup, ModifierGroupId, TaxClass,
};
use crate::media::MediaId;
use crate::registry::EntityStatus;
use crate::version::{Version, Versioned};
use pos_cloud_config::persistence::parse_registry_tenant;

mod store;

// --- catalog (Phase 2a, ADR-0066): the store-postgres rows converted to the CatalogStore domain ---

fn parse_catalog_item_id(text: &str) -> Result<MenuItemId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(MenuItemId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!("a catalog item id is not a ULID: {text}"))
        })
}

fn parse_catalog_menu_id(text: &str) -> Result<MenuId, CatalogStoreError> {
    text.parse::<Ulid>().map(MenuId::new).map_err(|_ignored| {
        CatalogStoreError::new(format!("a catalog menu id is not a ULID: {text}"))
    })
}

fn parse_catalog_menu_section_id(text: &str) -> Result<MenuSectionId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(MenuSectionId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!("a catalog menu section id is not a ULID: {text}"))
        })
}

fn parse_catalog_tax_class(text: &str) -> Result<TaxClassId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(TaxClassId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!("a catalog tax class id is not a ULID: {text}"))
        })
}

fn parse_catalog_category_id(text: &str) -> Result<ItemCategoryId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(ItemCategoryId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!("a catalog item category id is not a ULID: {text}"))
        })
}

fn parse_catalog_subcategory_id(text: &str) -> Result<ItemSubcategoryId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(ItemSubcategoryId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!(
                "a catalog item sub-category id is not a ULID: {text}"
            ))
        })
}

fn catalog_item_record(row: CatalogItemRow) -> Result<Versioned<CatalogItem>, CatalogStoreError> {
    let item_category_id = match row.item_category_id {
        Some(text) => Some(parse_catalog_category_id(&text)?),
        None => None,
    };
    let item_subcategory_id = match row.item_subcategory_id {
        Some(text) => Some(parse_catalog_subcategory_id(&text)?),
        None => None,
    };
    // The `name_translations` jsonb is a locale→name object we wrote ourselves; a value that does not
    // parse as such falls back to no translations (the item's `name` remains its caption) rather than
    // failing the whole list — a malformed blob must not take a store's menu away.
    let name_translations: BTreeMap<String, String> =
        serde_json::from_str(&row.name_translations).unwrap_or_default();
    // A malformed `course_id` degrades to "on no course" rather than failing the list, the same
    // never-blank posture the image below takes: a bad id must not take a store's menu away, and an
    // item on no course is a real and correct state (ADR-0130).
    let course_id = row
        .course_id
        .as_deref()
        .and_then(|text| text.parse::<Ulid>().ok())
        .map(CourseId::new);
    // A malformed `image_ref` (not a ULID) degrades to "no image" rather than failing the list — the
    // never-blank / placeholder posture (ADR-0075), the same as a media asset that was later deleted.
    let image_ref = row
        .image_ref
        .as_deref()
        .and_then(|text| text.parse::<Ulid>().ok())
        .map(MediaId::new);
    // The codes are an object this crate wrote; one that does not parse degrades to no codes, as the
    // names above do, rather than taking the store's menu away (ADR-0222).
    let codes = serde_json::from_str(&row.codes).unwrap_or_default();
    let version = Version::new(row.version);
    Ok(Versioned::new(
        CatalogItem {
            menu_item_id: parse_catalog_item_id(&row.menu_item_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            name: row.name,
            name_translations,
            tax_class_id: parse_catalog_tax_class(&row.tax_class_id)?,
            item_category_id,
            item_subcategory_id,
            course_id,
            image_ref,
            status: EntityStatus::from_db(&row.status),
            codes,
            combo: ItemCombo::from_columns(
                &row.kind,
                row.combo_tax_mode.as_deref(),
                row.combo_component_void.as_deref(),
            ),
        },
        version,
    ))
}

fn catalog_category_record(
    row: CatalogTaxonomyRow,
) -> Result<Versioned<ItemCategory>, CatalogStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        ItemCategory {
            item_category_id: parse_catalog_category_id(&row.id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_subcategory_record(
    row: CatalogTaxonomyRow,
) -> Result<Versioned<ItemSubcategory>, CatalogStoreError> {
    let parent = row.parent_id.ok_or_else(|| {
        CatalogStoreError::new("an item sub-category row is missing its parent category")
    })?;
    let version = Version::new(row.version);
    Ok(Versioned::new(
        ItemSubcategory {
            item_subcategory_id: parse_catalog_subcategory_id(&row.id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            item_category_id: parse_catalog_category_id(&parent)?,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_tax_class_record(
    row: CatalogTaxClassRow,
) -> Result<Versioned<TaxClass>, CatalogStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        TaxClass {
            tax_class_id: parse_catalog_tax_class(&row.tax_class_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn parse_catalog_display_category(text: &str) -> Result<DisplayCategoryId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(DisplayCategoryId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!(
                "a catalog display category id is not a ULID: {text}"
            ))
        })
}

fn parse_catalog_display_subcategory(
    text: &str,
) -> Result<DisplaySubcategoryId, CatalogStoreError> {
    text.parse::<Ulid>()
        .map(DisplaySubcategoryId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!(
                "a catalog display sub-category id is not a ULID: {text}"
            ))
        })
}

fn catalog_display_category_record(
    row: CatalogTaxonomyRow,
) -> Result<Versioned<DisplayCategory>, CatalogStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        DisplayCategory {
            display_category_id: parse_catalog_display_category(&row.id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            parent_display_category_id: row
                .parent_id
                .as_deref()
                .map(parse_catalog_display_category)
                .transpose()?,
            sort: row.sort,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_display_subcategory_record(
    row: CatalogTaxonomyRow,
) -> Result<Versioned<DisplaySubcategory>, CatalogStoreError> {
    let parent = row.parent_id.ok_or_else(|| {
        CatalogStoreError::new("a display sub-category row is missing its parent category")
    })?;
    let version = Version::new(row.version);
    Ok(Versioned::new(
        DisplaySubcategory {
            display_subcategory_id: parse_catalog_display_subcategory(&row.id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            display_category_id: parse_catalog_display_category(&parent)?,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_layout_button_record(
    row: CatalogLayoutButtonRow,
) -> Result<Versioned<LayoutButton>, CatalogStoreError> {
    let display_subcategory_id = match row.display_subcategory_id {
        Some(text) => Some(parse_catalog_display_subcategory(&text)?),
        None => None,
    };
    // A grid slot exists only when both column and row are stored; a flowing button has neither.
    let position = match (row.grid_column, row.grid_row) {
        (Some(column), Some(grid_row)) => {
            let column = u16::try_from(column).map_err(|_ignored| {
                CatalogStoreError::new("a layout button's grid column is out of range")
            })?;
            let row_index = u16::try_from(grid_row).map_err(|_ignored| {
                CatalogStoreError::new("a layout button's grid row is out of range")
            })?;
            Some(GridPosition {
                column,
                row: row_index,
            })
        }
        _ => None,
    };
    let version = Version::new(row.version);
    Ok(Versioned::new(
        LayoutButton {
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            sales_channel: Open::<SalesChannel>::parse(&row.sales_channel),
            display_category_id: parse_catalog_display_category(&row.display_category_id)?,
            display_subcategory_id,
            menu_item_id: parse_catalog_item_id(&row.menu_item_id)?,
            label: row.label,
            position,
            sort: row.sort,
        },
        version,
    ))
}

fn item_id_list_json(ids: &[MenuItemId]) -> Result<String, CatalogStoreError> {
    let raw: Vec<String> = ids.iter().map(ToString::to_string).collect();
    serde_json::to_string(&raw).map_err(|error| {
        CatalogStoreError::new(format!("could not serialise an item id list: {error}"))
    })
}

fn parse_catalog_item_id_list(json: &str) -> Result<Vec<MenuItemId>, CatalogStoreError> {
    let raw: Vec<String> = serde_json::from_str(json).map_err(|error| {
        CatalogStoreError::new(format!(
            "a modifier group's item id list is not valid JSON: {error}"
        ))
    })?;
    raw.iter().map(|text| parse_catalog_item_id(text)).collect()
}

/// Converts a stored course row into the domain [`Course`]
/// ([ADR-0130](../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
fn catalog_course_record(row: CatalogCourseRow) -> Result<Versioned<Course>, CatalogStoreError> {
    let course_id = row
        .course_id
        .parse::<Ulid>()
        .map(CourseId::new)
        .map_err(|error| {
            CatalogStoreError::new(format!("stored course id is not a ULID: {error}"))
        })?;
    let version = Version::new(row.version);
    Ok(Versioned::new(
        Course {
            course_id,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            name: row.name,
            sort: row.sort,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_modifier_group_record(
    row: CatalogModifierGroupRow,
    options: &[CatalogGroupOptionRow],
    assignments: &[CatalogGroupAssignmentRow],
) -> Result<Versioned<ModifierGroup>, CatalogStoreError> {
    let min_select = u16::try_from(row.min_select).map_err(|_ignored| {
        CatalogStoreError::new("a modifier group's min_select is out of range")
    })?;
    let max_select = u16::try_from(row.max_select).map_err(|_ignored| {
        CatalogStoreError::new("a modifier group's max_select is out of range")
    })?;
    let version = Version::new(row.version);
    let modifier_group_id = row
        .modifier_group_id
        .parse::<Ulid>()
        .map(ModifierGroupId::new)
        .map_err(|_ignored| {
            CatalogStoreError::new(format!(
                "a modifier group id is not a ULID: {}",
                row.modifier_group_id
            ))
        })?;
    let mut group = ModifierGroup::legacy(
        modifier_group_id,
        parse_registry_tenant(&row.tenant_id)
            .map_err(|error| CatalogStoreError::new(error.to_string()))?,
        row.name,
        (min_select, max_select),
        parse_catalog_item_id_list(&row.member_item_ids_json)?,
        parse_catalog_item_id_list(&row.attached_item_ids_json)?,
        EntityStatus::from_db(&row.status),
    );
    group.pricing_mode = Open::parse(&row.pricing_mode);
    group.split = row.split;
    group.kitchen_only = row.kitchen_only;
    group.name_translations =
        serde_json::from_str(&row.name_translations_json).map_err(|error| {
            CatalogStoreError::new(format!(
                "a modifier group's translations are not valid JSON: {error}"
            ))
        })?;
    group.options = options
        .iter()
        .map(group_option_record)
        .collect::<Result<_, _>>()?;
    group.assignments = assignments
        .iter()
        .map(group_assignment_record)
        .collect::<Result<_, _>>()?;
    Ok(Versioned::new(group, version))
}

fn group_option_record(row: &CatalogGroupOptionRow) -> Result<GroupOption, CatalogStoreError> {
    Ok(GroupOption {
        menu_item_id: parse_catalog_item_id(&row.menu_item_id)?,
        price_mode: Open::parse(&row.price_mode),
        price_amount: row.price_amount,
        price_bps: row.price_bps,
        preselected: row.preselected,
        max_quantity: u16::try_from(row.max_quantity).map_err(|_ignored| {
            CatalogStoreError::new("an option's max_quantity is out of range")
        })?,
        sort: row.sort,
        allocation_price: row.allocation_price,
    })
}

fn group_assignment_record(
    row: &CatalogGroupAssignmentRow,
) -> Result<GroupAssignment, CatalogStoreError> {
    let select = |value: Option<i32>| {
        value
            .map(u16::try_from)
            .transpose()
            .map_err(|_ignored| CatalogStoreError::new("an assignment's selection is out of range"))
    };
    Ok(GroupAssignment {
        menu_item_id: parse_catalog_item_id(&row.menu_item_id)?,
        min_select: select(row.min_select)?,
        max_select: select(row.max_select)?,
        sort: row.sort,
        option_overrides: serde_json::from_str(&row.option_overrides_json).map_err(|error| {
            CatalogStoreError::new(format!(
                "an assignment's overrides are not valid JSON: {error}"
            ))
        })?,
    })
}

/// The row a group's own columns are written as; its `version` is not read on a write.
fn modifier_group_row(group: &ModifierGroup) -> Result<CatalogModifierGroupRow, CatalogStoreError> {
    let mut synced = group.clone();
    synced.sync_legacy_lists();
    Ok(CatalogModifierGroupRow {
        modifier_group_id: group.modifier_group_id.to_string(),
        tenant_id: group.tenant_id.to_string(),
        name: group.name.clone(),
        min_select: i32::from(group.min_select),
        max_select: i32::from(group.max_select),
        member_item_ids_json: item_id_list_json(&synced.member_item_ids)?,
        attached_item_ids_json: item_id_list_json(&synced.attached_item_ids)?,
        status: group.status.as_str().to_owned(),
        version: String::new(),
        pricing_mode: group.pricing_mode.as_wire().to_owned(),
        split: group.split,
        kitchen_only: group.kitchen_only,
        name_translations_json: serde_json::to_string(&group.name_translations)
            .map_err(|error| CatalogStoreError::new(error.to_string()))?,
    })
}

/// The rows a group's options and assignments are written as.
fn group_link_rows(
    group: &ModifierGroup,
) -> Result<(Vec<CatalogGroupOptionRow>, Vec<CatalogGroupAssignmentRow>), CatalogStoreError> {
    let options = group
        .options
        .iter()
        .map(|option| CatalogGroupOptionRow {
            modifier_group_id: group.modifier_group_id.to_string(),
            menu_item_id: option.menu_item_id.to_string(),
            price_mode: option.price_mode.as_wire().to_owned(),
            price_amount: option.price_amount,
            price_bps: option.price_bps,
            preselected: option.preselected,
            max_quantity: i32::from(option.max_quantity),
            sort: option.sort,
            allocation_price: option.allocation_price,
        })
        .collect();
    let assignments = group
        .assignments
        .iter()
        .map(|assignment| {
            Ok(CatalogGroupAssignmentRow {
                modifier_group_id: group.modifier_group_id.to_string(),
                menu_item_id: assignment.menu_item_id.to_string(),
                min_select: assignment.min_select.map(i32::from),
                max_select: assignment.max_select.map(i32::from),
                sort: assignment.sort,
                option_overrides_json: serde_json::to_string(&assignment.option_overrides)
                    .map_err(|error| {
                        CatalogStoreError::new(format!("could not serialise overrides: {error}"))
                    })?,
            })
        })
        .collect::<Result<_, CatalogStoreError>>()?;
    Ok((options, assignments))
}

fn catalog_menu_record(row: CatalogMenuRow) -> Result<Versioned<Menu>, CatalogStoreError> {
    let parent_menu_id = match row.parent_menu_id {
        Some(text) => Some(parse_catalog_menu_id(&text)?),
        None => None,
    };
    let version = Version::new(row.version);
    Ok(Versioned::new(
        Menu {
            menu_id: parse_catalog_menu_id(&row.menu_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            name: row.name,
            parent_menu_id,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_menu_section_record(
    row: CatalogMenuSectionRow,
) -> Result<Versioned<MenuSection>, CatalogStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        MenuSection {
            menu_section_id: parse_catalog_menu_section_id(&row.menu_section_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            menu_id: parse_catalog_menu_id(&row.menu_id)?,
            name: row.name,
            sort: row.sort,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn catalog_placement_record(
    row: &CatalogPlacementRow,
) -> Result<Versioned<MenuPlacement>, CatalogStoreError> {
    let prices: Vec<ChannelPrice> = serde_json::from_str(&row.prices_json).map_err(|error| {
        CatalogStoreError::new(format!(
            "a placement's stored prices are not valid JSON: {error}"
        ))
    })?;
    let availability: Vec<PublishedSchedule> = serde_json::from_str(&row.availability_json)
        .map_err(|error| {
            CatalogStoreError::new(format!(
                "a placement's stored availability is not valid JSON: {error}"
            ))
        })?;
    let list_prices: Vec<ListPrice> =
        serde_json::from_str(&row.list_prices_json).map_err(|error| {
            CatalogStoreError::new(format!(
                "a placement's stored list prices are not valid JSON: {error}"
            ))
        })?;
    let menu_section_id = match &row.menu_section_id {
        Some(text) => Some(parse_catalog_menu_section_id(text)?),
        None => None,
    };
    Ok(Versioned::new(
        MenuPlacement {
            tenant_id: parse_registry_tenant(&row.tenant_id)
                .map_err(|error| CatalogStoreError::new(error.to_string()))?,
            menu_id: parse_catalog_menu_id(&row.menu_id)?,
            menu_item_id: parse_catalog_item_id(&row.menu_item_id)?,
            menu_section_id,
            prices,
            available: row.available,
            availability,
            list_prices,
        },
        Version::new(row.version.clone()),
    ))
}

/// Converts a stored price rule into the domain [`MenuPriceRule`] (ADR-0292).
fn price_rule_record(row: &CatalogPriceRuleRow) -> Result<MenuPriceRule, CatalogStoreError> {
    Ok(MenuPriceRule {
        tenant_id: parse_registry_tenant(&row.tenant_id)
            .map_err(|error| CatalogStoreError::new(error.to_string()))?,
        menu_id: parse_catalog_menu_id(&row.menu_id)?,
        sales_channel: Open::parse(&row.sales_channel),
        // Stored as `''` for the channel's own rule (ADR-0300 decision 2), which parses as none.
        price_list_code: pos_proto::menu::PriceListCode::parse(&row.price_list_code),
        base_sales_channel: Open::parse(&row.base_sales_channel),
        adjust_mode: Open::parse(&row.adjust_mode),
        amount: row.amount,
        bps: row.bps,
        rounding_step: row.rounding_step,
    })
}
