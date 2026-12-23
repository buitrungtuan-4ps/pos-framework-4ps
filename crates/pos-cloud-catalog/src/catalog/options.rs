// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A modifier group's options and item assignments, the data that lives on the link
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use pos_proto::ids::{MenuItemId, TenantId};
use pos_proto::menu::{GroupPricingMode, OptionPriceMode};
use pos_proto::wire_enum::Open;

use super::{ModifierGroup, ModifierGroupId};
use crate::registry::EntityStatus;

/// One option of a group: the master item it offers and only what belongs to that link
/// ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
/// decisions 2–3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GroupOption {
    /// The master item offered.
    pub menu_item_id: MenuItemId,
    /// How it is priced; unspecified reads as `INHERIT` (or `FREE` under a combo).
    #[serde(default)]
    pub price_mode: Open<OptionPriceMode>,
    /// Minor units, for `FIXED` and `ITEM_PLUS_AMOUNT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price_amount: Option<i64>,
    /// Basis points, for `ITEM_PLUS_PERCENT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price_bps: Option<i32>,
    /// Chosen before anyone taps.
    #[serde(default)]
    pub preselected: bool,
    /// How many of it one line may take, 1–99.
    #[serde(default = "one")]
    pub max_quantity: u16,
    /// Its place in the group; ties by item id.
    #[serde(default)]
    pub sort: i32,
    /// What one of it weighs when a combo's price is split, in minor units, above zero: used
    /// only where its item has no standalone price on the channel
    /// ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
    /// decision 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub allocation_price: Option<i64>,
}

/// The default [`GroupOption::max_quantity`].
const fn one() -> u16 {
    1
}

/// One item's overrides of one option's price or preselection (ADR-0291 decision 4). Absent = the
/// option's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct OptionOverride {
    /// The option overridden.
    pub menu_item_id: MenuItemId,
    /// Its price mode on this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price_mode: Option<Open<OptionPriceMode>>,
    /// Its amount on this item, minor units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price_amount: Option<i64>,
    /// Its basis points on this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price_bps: Option<i32>,
    /// Whether it is preselected on this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub preselected: Option<bool>,
}

/// A group attached to one item, with that item's overrides of the group's rule
/// (ADR-0291 decision 4). Absent = the group's own value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct GroupAssignment {
    /// The item the group is attached to.
    pub menu_item_id: MenuItemId,
    /// The fewest choices on this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub min_select: Option<u16>,
    /// The most choices on this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub max_select: Option<u16>,
    /// The group's place among the item's groups; ties by group id.
    #[serde(default)]
    pub sort: i32,
    /// Per-option overrides on this item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub option_overrides: Vec<OptionOverride>,
}

impl GroupOption {
    /// An option priced as its item is, as every option was before ADR-0291.
    #[must_use]
    pub fn inherit(menu_item_id: MenuItemId, sort: i32) -> Self {
        Self {
            menu_item_id,
            price_mode: Open::from_known(OptionPriceMode::Unspecified),
            price_amount: None,
            price_bps: None,
            preselected: false,
            max_quantity: 1,
            sort,
            allocation_price: None,
        }
    }
}

impl GroupAssignment {
    /// An attachment with no override, as every attachment was before ADR-0291.
    #[must_use]
    pub const fn plain(menu_item_id: MenuItemId, sort: i32) -> Self {
        Self {
            menu_item_id,
            min_select: None,
            max_select: None,
            sort,
            option_overrides: Vec::new(),
        }
    }
}

impl ModifierGroup {
    /// A group with no ADR-0291 data: summed, not split, for the guest, untranslated, its options
    /// and assignments read from the legacy lists.
    #[must_use]
    pub fn legacy(
        modifier_group_id: ModifierGroupId,
        tenant_id: TenantId,
        name: String,
        (min_select, max_select): (u16, u16),
        member_item_ids: Vec<MenuItemId>,
        attached_item_ids: Vec<MenuItemId>,
        status: EntityStatus,
    ) -> Self {
        Self {
            modifier_group_id,
            tenant_id,
            name,
            min_select,
            max_select,
            member_item_ids,
            attached_item_ids,
            status,
            pricing_mode: Open::from_known(GroupPricingMode::Unspecified),
            split: false,
            kitchen_only: false,
            name_translations: BTreeMap::new(),
            options: Vec::new(),
            assignments: Vec::new(),
        }
    }

    /// The options, or for a group authored before them one inheriting option per legacy member,
    /// in member order.
    #[must_use]
    pub fn effective_options(&self) -> Vec<GroupOption> {
        if !self.options.is_empty() {
            return self.options.clone();
        }
        self.member_item_ids
            .iter()
            .zip(0_i32..)
            .map(|(id, sort)| GroupOption::inherit(*id, sort))
            .collect()
    }

    /// The assignments, or for a group authored before them one plain assignment per legacy
    /// attachment.
    #[must_use]
    pub fn effective_assignments(&self) -> Vec<GroupAssignment> {
        if !self.assignments.is_empty() {
            return self.assignments.clone();
        }
        self.attached_item_ids
            .iter()
            .map(|id| GroupAssignment::plain(*id, 0))
            .collect()
    }

    /// Fills the legacy lists from the options and assignments, so a rolled-back binary and the
    /// compiler that predates them read the same group. A no-op on a group that has neither.
    pub fn sync_legacy_lists(&mut self) {
        if !self.options.is_empty() {
            let mut options = self.options.clone();
            options.sort_by(|a, b| (a.sort, a.menu_item_id).cmp(&(b.sort, b.menu_item_id)));
            self.member_item_ids = options.iter().map(|option| option.menu_item_id).collect();
        }
        if !self.assignments.is_empty() {
            self.attached_item_ids = self
                .assignments
                .iter()
                .map(|assignment| assignment.menu_item_id)
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::{MenuItemId, ModifierGroupId, TenantId};
    use pos_proto::menu::OptionPriceMode;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::{GroupAssignment, GroupOption, ModifierGroup};
    use crate::registry::EntityStatus;

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    fn legacy() -> ModifierGroup {
        ModifierGroup::legacy(
            ModifierGroupId::new(Ulid::from_u128(9)),
            TenantId::new(Ulid::from_u128(1)),
            "Size".to_owned(),
            (1, 1),
            vec![item(602), item(601)],
            vec![item(500)],
            EntityStatus::Active,
        )
    }

    #[test]
    fn a_group_authored_before_options_reads_one_inheriting_option_per_member_in_member_order() {
        let options = legacy().effective_options();
        assert_eq!(
            options,
            vec![
                GroupOption::inherit(item(602), 0),
                GroupOption::inherit(item(601), 1)
            ]
        );
        assert_eq!(
            legacy().effective_assignments(),
            vec![GroupAssignment::plain(item(500), 0)]
        );
    }

    #[test]
    fn options_and_assignments_fill_the_legacy_lists_in_display_order() {
        let mut group = legacy();
        let mut dear = GroupOption::inherit(item(602), 1);
        dear.price_mode = Open::from_known(OptionPriceMode::ItemPlusAmount);
        dear.price_amount = Some(50_000);
        group.options = vec![dear, GroupOption::inherit(item(601), 0)];
        group.assignments = vec![
            GroupAssignment::plain(item(501), 0),
            GroupAssignment::plain(item(500), 1),
        ];
        group.sync_legacy_lists();
        assert_eq!(group.member_item_ids, vec![item(601), item(602)]);
        assert_eq!(group.attached_item_ids, vec![item(501), item(500)]);
    }
}
