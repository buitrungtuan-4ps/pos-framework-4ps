// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The option and assignment fields a modifier-group request may carry, and the rules they must
//! meet before the group is stored
//! ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).

use std::collections::BTreeMap;

use axum::response::Response;
use pos_cloud_api::refusal::unprocessable_violations;
use pos_proto::menu::GroupPricingMode;
use pos_proto::wire_enum::Open;

use super::catalog_error_response;
use crate::catalog::option_rules::{nesting_violation, option_violations};
use crate::catalog::{CatalogStore, GroupAssignment, GroupOption, ModifierGroup};

/// The ADR-0291 fields of a create or update. Each absent keeps what the group had: an older
/// console that sends only `member_item_ids` and `attached_item_ids` keeps every option's price and
/// every item's override for the ids it still sends.
#[derive(Debug, Clone, Default)]
pub(super) struct LinkFields {
    /// How the group's choices add up: `GROUP_PRICING_MODE_SUM`, `_MAX` or `_AVERAGE_ROUND_UP`.
    pub(super) pricing_mode: Option<Open<GroupPricingMode>>,
    /// Each choice is 1/N of one item (half-and-half).
    pub(super) split: Option<bool>,
    /// Preset notes, printed for the kitchen only.
    pub(super) kitchen_only: Option<bool>,
    /// The group's name per locale.
    pub(super) name_translations: Option<BTreeMap<String, String>>,
    /// The options, replacing `member_item_ids` when present.
    pub(super) options: Option<Vec<GroupOption>>,
    /// The item attachments with their overrides, replacing `attached_item_ids` when present.
    pub(super) assignments: Option<Vec<GroupAssignment>>,
}

impl LinkFields {
    /// Applies these fields to `record`, built from the request's legacy fields, keeping from
    /// `stored` whatever the request leaves out.
    pub(super) fn apply(self, record: &mut ModifierGroup, stored: Option<&ModifierGroup>) {
        let kept = |pick: fn(&ModifierGroup) -> bool| stored.is_some_and(pick);
        record.pricing_mode = self.pricing_mode.unwrap_or_else(|| {
            stored.map_or_else(
                || Open::from_known(GroupPricingMode::Unspecified),
                |group| group.pricing_mode.clone(),
            )
        });
        record.split = self.split.unwrap_or_else(|| kept(|group| group.split));
        record.kitchen_only = self
            .kitchen_only
            .unwrap_or_else(|| kept(|group| group.kitchen_only));
        record.name_translations = self.name_translations.unwrap_or_else(|| {
            stored.map_or_else(BTreeMap::new, |group| group.name_translations.clone())
        });
        record.options = self
            .options
            .unwrap_or_else(|| kept_options(&record.member_item_ids, stored));
        record.assignments = self
            .assignments
            .unwrap_or_else(|| kept_assignments(&record.attached_item_ids, stored));
        record.sync_legacy_lists();
    }
}

/// The stored options for the members a legacy request still lists, in its order; empty when the
/// group had none, so it stays a legacy group.
fn kept_options(
    members: &[pos_proto::ids::MenuItemId],
    stored: Option<&ModifierGroup>,
) -> Vec<GroupOption> {
    let Some(group) = stored.filter(|group| !group.options.is_empty()) else {
        return Vec::new();
    };
    members
        .iter()
        .zip(0_i32..)
        .map(|(id, sort)| {
            group
                .options
                .iter()
                .find(|option| option.menu_item_id == *id)
                .map_or_else(
                    || GroupOption::inherit(*id, sort),
                    |option| GroupOption {
                        sort,
                        ..option.clone()
                    },
                )
        })
        .collect()
}

/// The stored assignments for the items a legacy request still attaches, in its order.
fn kept_assignments(
    attached: &[pos_proto::ids::MenuItemId],
    stored: Option<&ModifierGroup>,
) -> Vec<GroupAssignment> {
    let Some(group) = stored.filter(|group| !group.assignments.is_empty()) else {
        return Vec::new();
    };
    attached
        .iter()
        .map(|id| {
            group
                .assignments
                .iter()
                .find(|assignment| assignment.menu_item_id == *id)
                .cloned()
                .unwrap_or_else(|| GroupAssignment::plain(*id, 0))
        })
        .collect()
}

/// The tenant's groups, for the nesting rule and for what an update keeps.
pub(super) async fn tenant_groups<Cat: CatalogStore>(
    catalog: &Cat,
    record: &ModifierGroup,
) -> Result<Vec<ModifierGroup>, Response> {
    catalog
        .list_modifier_groups(record.tenant_id)
        .await
        .map(|rows| rows.into_iter().map(|row| row.record).collect())
        .map_err(|error| catalog_error_response(&error))
}

/// The `422` naming every field of `record` that breaks ADR-0291's rules, beside `groups`, or
/// `None` when it may be stored.
pub(super) fn link_refusal(groups: &[ModifierGroup], record: &ModifierGroup) -> Option<Response> {
    let mut violations = option_violations(record);
    violations.extend(nesting_violation(groups, record));
    (!violations.is_empty()).then(|| unprocessable_violations(&violations))
}
