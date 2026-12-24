// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The option and assignment fields a modifier-group request may carry, and the rules they must
//! meet before the group is stored
//! ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).

use std::collections::BTreeMap;

use axum::response::Response;

use pos_cloud_api::refusal::unprocessable_violations;
use pos_cloud_api::response::permission_denied;
use pos_proto::menu::GroupPricingMode;
use pos_proto::wire_enum::Open;

use super::catalog_error_response;
use crate::auth::admin::AdminContext;
use crate::auth::console_rbac::{ConsolePermission, role_grants};
use crate::catalog::negative_price::sets_negative_price;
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

/// The `403` naming `console.catalog.negative_option_price` when storing `record` over `stored` would
/// add or change an option price that takes money off and the acting admin's role lacks it, or `None`
/// ([ADR-0301](../../../../../docs/adr/0301-an-option-price-that-takes-money-off-needs-its-own-permission.md)).
/// A figure already stored and kept as it is needs only the route's own permission.
pub(super) fn negative_price_refusal(
    context: &AdminContext,
    stored: Option<&ModifierGroup>,
    record: &ModifierGroup,
) -> Option<Response> {
    let permission = ConsolePermission::SetNegativeOptionPrice;
    (sets_negative_price(stored, record) && !role_grants(context.admin.role, permission))
        .then(|| permission_denied(permission.meta().id))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use pos_proto::ids::{MenuItemId, ModifierGroupId, TenantId};
    use pos_proto::menu::OptionPriceMode;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::negative_price_refusal;
    use crate::auth::admin::{AdminContext, AdminRole, AdminStatus, AdminUser};
    use crate::catalog::{GroupOption, ModifierGroup};
    use crate::registry::EntityStatus;

    fn acting(role: AdminRole) -> AdminContext {
        AdminContext {
            admin: AdminUser {
                id: "admin-1".to_owned(),
                email: "someone@example.test".to_owned(),
                name: "N".to_owned(),
                role,
                status: AdminStatus::Active,
            },
        }
    }

    /// A group whose one option, "No cheese", is the item's price plus `amount`.
    fn no_cheese(amount: i64) -> ModifierGroup {
        let mut group = ModifierGroup::legacy(
            ModifierGroupId::new(Ulid::from_u128(9)),
            TenantId::new(Ulid::from_u128(1)),
            "Cheese".to_owned(),
            (0, 1),
            Vec::new(),
            Vec::new(),
            EntityStatus::Active,
        );
        let mut option = GroupOption::inherit(MenuItemId::new(Ulid::from_u128(601)), 0);
        option.price_mode = Open::from_known(OptionPriceMode::ItemPlusAmount);
        option.price_amount = Some(amount);
        group.options = vec![option];
        group
    }

    #[tokio::test]
    async fn a_role_without_the_permission_is_refused_naming_it() {
        let Some(refused) =
            negative_price_refusal(&acting(AdminRole::Ops), None, &no_cheese(-10_000))
        else {
            panic!("a price that takes money off needs the permission");
        };
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
        let body = axum::body::to_bytes(refused.into_body(), 4096)
            .await
            .map(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes));
        let Ok(Ok(body)) = body else {
            panic!("a JSON refusal");
        };
        assert_eq!(body["error"]["status"], "PERMISSION_DENIED");
        assert_eq!(
            body["error"]["missing_permission"],
            "console.catalog.negative_option_price"
        );
        assert_eq!(
            body["error"]["missing_permission_label_key"],
            "permission.console.catalog.negative_option_price"
        );
    }

    #[test]
    fn owner_and_admin_may_and_a_kept_figure_needs_nothing() {
        let stored = no_cheese(-10_000);
        for role in [AdminRole::Owner, AdminRole::Admin] {
            assert!(negative_price_refusal(&acting(role), None, &stored).is_none());
        }
        // A legacy figure kept as it is, under a new name, needs only the route's permission.
        let mut renamed = stored.clone();
        renamed.name = "Cheese choices".to_owned();
        assert!(negative_price_refusal(&acting(AdminRole::Ops), Some(&stored), &renamed).is_none());
        assert!(
            negative_price_refusal(&acting(AdminRole::Ops), Some(&stored), &no_cheese(-5_000))
                .is_some()
        );
    }
}
