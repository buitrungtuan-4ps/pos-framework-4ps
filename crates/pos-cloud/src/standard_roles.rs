// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The standard role set, the same in every deployment
//! ([ADR-0294](../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
//! decision 1): Super Admin, Admin, Country Manager, Branch Manager, Store Manager, Store Leader,
//! Store Cashier, Store Service, Kitchen and Viewer.
//!
//! **No parallel system.** Each standard role is built on what exists: the console's fixed roles
//! (`AdminRole`, ADR-0067) for what it may do in the console, and the store's built-in roles
//! (`pos_core::permission::Role`, ADR-0158) for what it may do at a store. Its permissions are read
//! from the two compile-forced catalogues through those, never listed here, so a permission added to
//! a catalogue reaches the standard roles that its default roles reach. The store side is seeded into
//! every tenant as editable role templates ([`crate::starting_roles`]); the console side is the
//! console role it names, until grants with a scope land (ADR-0294 decision 2).

use pos_cloud_api::auth::admin::AdminRole;
use pos_cloud_api::auth::console_rbac::{ConsolePermission, role_grants};
use pos_core::permission::Role;

use crate::starting_roles::starting_role_grants;

/// One standard role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardRole {
    /// Its token, `STANDARD_ROLE_*`.
    pub token: &'static str,
    /// The translation key of its label, `people.standardRole.<name>`.
    pub label_key: &'static str,
    /// The scope it is granted at unless HQ says otherwise, `GRANT_SCOPE_*` (ADR-0294 decision 2).
    pub default_scope: &'static str,
    /// The console role it is built on, if it works in the console.
    pub console_role: Option<AdminRole>,
    /// The store's built-in role it is built on, if it works at a store.
    pub store_role: Option<Role>,
    /// The token of the starting role template a tenant holds it as, `people.startingRole.<key>`,
    /// if it works at a store.
    pub preset_key: Option<&'static str>,
}

impl StandardRole {
    /// The console permission ids it grants, in catalogue order.
    #[must_use]
    pub fn console_permissions(&self) -> Vec<&'static str> {
        self.console_role.map_or_else(Vec::new, |role| {
            ConsolePermission::ALL
                .iter()
                .filter(|permission| role_grants(role, **permission))
                .map(|permission| permission.meta().id)
                .collect()
        })
    }

    /// The store permission ids it grants directly and those it grants only with approval, each
    /// sorted, as its starting role template grants them.
    #[must_use]
    pub fn store_permissions(&self) -> (Vec<String>, Vec<String>) {
        self.store_role
            .map_or_else(Default::default, starting_role_grants)
    }
}

const fn role(
    token: &'static str,
    label_key: &'static str,
    default_scope: &'static str,
    console_role: Option<AdminRole>,
    store: Option<(Role, &'static str)>,
) -> StandardRole {
    let (store_role, preset_key) = match store {
        Some((role, key)) => (Some(role), Some(key)),
        None => (None, None),
    };
    StandardRole {
        token,
        label_key,
        default_scope,
        console_role,
        store_role,
        preset_key,
    }
}

/// The standard role set, in the order ADR-0294 decision 1 lists it.
pub const STANDARD_ROLES: &[StandardRole] = &[
    role(
        "STANDARD_ROLE_SUPER_ADMIN",
        "people.standardRole.super_admin",
        "GRANT_SCOPE_PLATFORM",
        Some(AdminRole::Owner),
        None,
    ),
    role(
        "STANDARD_ROLE_ADMIN",
        "people.standardRole.admin",
        "GRANT_SCOPE_TENANT",
        Some(AdminRole::Admin),
        None,
    ),
    role(
        "STANDARD_ROLE_COUNTRY_MANAGER",
        "people.standardRole.country_manager",
        "GRANT_SCOPE_COUNTRY",
        Some(AdminRole::Ops),
        Some((Role::Manager, "country_manager")),
    ),
    role(
        "STANDARD_ROLE_BRANCH_MANAGER",
        "people.standardRole.branch_manager",
        "GRANT_SCOPE_STORE_GROUP",
        Some(AdminRole::Ops),
        Some((Role::Manager, "branch_manager")),
    ),
    role(
        "STANDARD_ROLE_STORE_MANAGER",
        "people.standardRole.store_manager",
        "GRANT_SCOPE_STORE",
        None,
        Some((Role::Manager, "manager")),
    ),
    role(
        "STANDARD_ROLE_STORE_LEADER",
        "people.standardRole.store_leader",
        "GRANT_SCOPE_STORE",
        None,
        Some((Role::Supervisor, "supervisor")),
    ),
    role(
        "STANDARD_ROLE_STORE_CASHIER",
        "people.standardRole.store_cashier",
        "GRANT_SCOPE_STORE",
        None,
        Some((Role::Cashier, "cashier")),
    ),
    role(
        "STANDARD_ROLE_STORE_SERVICE",
        "people.standardRole.store_service",
        "GRANT_SCOPE_STORE",
        None,
        Some((Role::Server, "server")),
    ),
    role(
        "STANDARD_ROLE_KITCHEN",
        "people.standardRole.kitchen",
        "GRANT_SCOPE_STORE",
        None,
        Some((Role::Cook, "cook")),
    ),
    role(
        "STANDARD_ROLE_VIEWER",
        "people.standardRole.viewer",
        "GRANT_SCOPE_TENANT",
        Some(AdminRole::Viewer),
        None,
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use pos_core::permission::Role;

    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;

    use super::STANDARD_ROLES;
    use crate::people::seeded_standard_role;
    use crate::starting_roles::{AREA_PRESETS, preset_name, starting_role_id};

    #[test]
    fn the_set_is_the_ten_the_adr_lists_with_distinct_tokens_and_scopes_it_knows() {
        assert_eq!(STANDARD_ROLES.len(), 10);
        let tokens: BTreeSet<_> = STANDARD_ROLES.iter().map(|role| role.token).collect();
        assert_eq!(tokens.len(), 10);
        for role in STANDARD_ROLES {
            assert!(role.token.starts_with("STANDARD_ROLE_"), "{}", role.token);
            assert!(
                [
                    "GRANT_SCOPE_PLATFORM",
                    "GRANT_SCOPE_TENANT",
                    "GRANT_SCOPE_COUNTRY",
                    "GRANT_SCOPE_STORE_GROUP",
                    "GRANT_SCOPE_STORE",
                ]
                .contains(&role.default_scope),
                "{}",
                role.token
            );
            assert!(
                role.console_role.is_some() || role.store_role.is_some(),
                "{} grants something",
                role.token
            );
        }
    }

    #[test]
    fn every_store_side_role_is_a_preset_the_tenant_is_seeded_with_and_named_in_each_language() {
        let built_in: BTreeSet<String> = Role::ALL
            .iter()
            .map(|role| role.as_token().to_ascii_lowercase())
            .collect();
        let area: BTreeSet<&str> = AREA_PRESETS.iter().map(|(_, _, key)| *key).collect();
        for role in STANDARD_ROLES {
            let Some(key) = role.preset_key else {
                continue;
            };
            assert!(
                built_in.contains(key) || area.contains(key),
                "{} is seeded",
                role.token
            );
            for language in ["en", "vi", "ja"] {
                assert!(
                    preset_name(key, Some(language)).is_some(),
                    "{key} is named in {language}"
                );
            }
        }
    }

    /// The people crate reads a role's standard role from its id; its table is this set's seeding.
    #[test]
    fn a_seeded_preset_reads_back_as_the_standard_role_built_on_it() {
        let tenant = TenantId::new(Ulid::from_u128(0x0190_0000_0000_0000_0000_0000_0000_0B00));
        let place_of = |key: &str| {
            (1_u8..)
                .zip(Role::ALL.iter())
                .find(|(_, role)| role.as_token().eq_ignore_ascii_case(key))
                .map(|(place, _)| place)
                .or_else(|| {
                    AREA_PRESETS
                        .iter()
                        .find(|(_, _, area)| *area == key)
                        .map(|p| p.0)
                })
        };
        let mut named = BTreeSet::new();
        for role in STANDARD_ROLES {
            if let Some(key) = role.preset_key {
                let place = place_of(key).expect("seeded");
                let id = starting_role_id(tenant, place);
                assert_eq!(seeded_standard_role(tenant, id), Some(role.token), "{key}");
                named.insert(place);
            }
        }
        for place in 1..=8 {
            if !named.contains(&place) {
                let id = starting_role_id(tenant, place);
                assert_eq!(seeded_standard_role(tenant, id), None, "place {place}");
            }
        }
    }

    #[test]
    fn grants_come_from_the_catalogues_through_the_roles_each_is_built_on() {
        let find = |token| {
            STANDARD_ROLES
                .iter()
                .find(|role| role.token == token)
                .copied()
                .expect("listed")
        };
        let viewer = find("STANDARD_ROLE_VIEWER");
        assert!(viewer.store_permissions().0.is_empty());
        assert!(
            !viewer
                .console_permissions()
                .contains(&"console.config.publish")
        );
        let super_admin = find("STANDARD_ROLE_SUPER_ADMIN");
        assert!(
            super_admin
                .console_permissions()
                .contains(&"console.config.publish")
        );
        let branch = find("STANDARD_ROLE_BRANCH_MANAGER");
        let store = find("STANDARD_ROLE_STORE_MANAGER");
        assert_eq!(branch.store_permissions(), store.store_permissions());
        assert!(!branch.console_permissions().is_empty());
        assert!(store.console_permissions().is_empty());
    }
}
