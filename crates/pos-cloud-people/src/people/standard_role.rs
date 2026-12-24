// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which standard role a role template comes from
//! ([ADR-0294](../../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
//! decision 1), read from its id.
//!
//! A tenant's starting roles are seeded with ids derived from the tenant's own: the tenant's ULID
//! with the last byte replaced by the preset's place, counted from one (`pos-cloud`'s
//! `starting_roles::starting_role_id`). So a role's id alone says whether it was seeded and as which
//! preset, whatever HQ has since renamed it to or changed it to grant, and nothing is stored for it.
//! A role HQ created has a minted id, which agrees with its tenant's in its first fifteen bytes one
//! time in 2^72 at worst.

use pos_proto::ids::TenantId;

use super::RoleTemplateId;

/// The standard role each seeded place stands for. Place 1 is the HQ preset (the store's built-in
/// owner role), which no standard role is built on, so it is absent. `pos-cloud`'s
/// `standard_roles` tests hold this table to its standard role set and to the places its seeding
/// uses.
const SEEDED_STANDARD_ROLES: [(u8, &str); 7] = [
    (2, "STANDARD_ROLE_STORE_MANAGER"),
    (3, "STANDARD_ROLE_STORE_LEADER"),
    (4, "STANDARD_ROLE_STORE_CASHIER"),
    (5, "STANDARD_ROLE_STORE_SERVICE"),
    (6, "STANDARD_ROLE_KITCHEN"),
    (7, "STANDARD_ROLE_COUNTRY_MANAGER"),
    (8, "STANDARD_ROLE_BRANCH_MANAGER"),
];

/// The standard role (`STANDARD_ROLE_*`) the role `role` of `tenant` was seeded as, or `None` for a
/// role HQ created and for the HQ preset.
#[must_use]
pub fn seeded_standard_role(tenant: TenantId, role: RoleTemplateId) -> Option<&'static str> {
    let tenant = tenant.as_ulid().to_u128();
    let role = role.as_ulid().to_u128();
    if role & !0xFF != tenant & !0xFF {
        return None;
    }
    let place = u8::try_from(role & 0xFF).ok()?;
    SEEDED_STANDARD_ROLES
        .iter()
        .find(|(seeded, _)| *seeded == place)
        .map(|(_, token)| *token)
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;

    use super::{RoleTemplateId, seeded_standard_role};

    const TENANT: u128 = 0x0190_0000_0000_0000_0000_0000_0000_0A17;

    fn role(id: u128) -> RoleTemplateId {
        RoleTemplateId::new(Ulid::from_u128(id))
    }

    #[test]
    fn a_seeded_place_names_its_standard_role_and_the_hq_preset_names_none() {
        let tenant = TenantId::new(Ulid::from_u128(TENANT));
        let at = |place: u128| seeded_standard_role(tenant, role((TENANT & !0xFF) | place));
        assert_eq!(at(1), None);
        assert_eq!(at(2), Some("STANDARD_ROLE_STORE_MANAGER"));
        assert_eq!(at(6), Some("STANDARD_ROLE_KITCHEN"));
        assert_eq!(at(8), Some("STANDARD_ROLE_BRANCH_MANAGER"));
        assert_eq!(at(9), None);
    }

    #[test]
    fn a_role_whose_id_is_not_derived_from_the_tenants_names_none() {
        let tenant = TenantId::new(Ulid::from_u128(TENANT));
        assert_eq!(
            seeded_standard_role(tenant, role((TENANT ^ (1 << 64)) | 2)),
            None
        );
        let other = TenantId::new(Ulid::from_u128(TENANT + 0x100));
        assert_eq!(
            seeded_standard_role(other, role((TENANT & !0xFF) | 2)),
            None
        );
    }
}
