// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which of a principal's grants decide at a store: the most specific scope that reaches it
//! ([ADR-0294](../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
//! decision 2).
//!
//! A grant is a role at a scope: the platform (the deployment), a tenant, a country within a tenant
//! (ISO 3166-1 alpha-2, reaching the stores whose published locale names it), a store group, or one
//! store. At a store, only the grants at the **most specific** scope that reaches it count, and the
//! grants at that one level add up. So a Country Manager made Store Manager of one store holds, at
//! that store, the store's grant alone; at every other store of the country, the country's.
//!
//! Pure and sans-I/O: the caller says what the store is (its tenant, country, groups and id) and
//! which grants the principal holds. The same function serves a person and an API key, a service
//! account (decision 5). It is generic over the role and the store-group id, which live outside the
//! core.

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;

/// Where a grant applies (ADR-0294 decision 2). `GRANT_SCOPE_UNSPECIFIED` has no value here: a
/// grant without a scope is refused before it reaches this type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GrantScope<G> {
    /// Every store of every tenant in the deployment.
    Platform,
    /// Every store of one tenant.
    Tenant(TenantId),
    /// Every store of one tenant whose published locale names the country.
    Country(TenantId, CountryCode),
    /// Every member of one store group.
    StoreGroup(G),
    /// One store.
    Store(StoreId),
}

impl<G: PartialEq> GrantScope<G> {
    /// How specific the scope is: the platform 0, up to one store 4.
    #[must_use]
    pub const fn specificity(&self) -> u8 {
        match self {
            Self::Platform => 0,
            Self::Tenant(_) => 1,
            Self::Country(..) => 2,
            Self::StoreGroup(_) => 3,
            Self::Store(_) => 4,
        }
    }

    /// Whether the scope reaches `store`. A country reaches only a store whose locale names one.
    #[must_use]
    pub fn reaches(&self, store: &StoreReach<'_, G>) -> bool {
        match self {
            Self::Platform => true,
            Self::Tenant(tenant) => *tenant == store.tenant_id,
            Self::Country(tenant, country) => {
                *tenant == store.tenant_id && store.country == Some(*country)
            }
            Self::StoreGroup(group) => store.store_groups.contains(group),
            Self::Store(store_id) => *store_id == store.store_id,
        }
    }
}

/// What a store is, for deciding which grants reach it.
#[derive(Debug, Clone, Copy)]
pub struct StoreReach<'a, G> {
    /// Its tenant.
    pub tenant_id: TenantId,
    /// The country its published locale names, if it publishes one.
    pub country: Option<CountryCode>,
    /// The store groups it is a member of.
    pub store_groups: &'a [G],
    /// The store.
    pub store_id: StoreId,
}

/// A role a principal holds at a scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedGrant<R, G> {
    /// The role granted.
    pub role: R,
    /// Where.
    pub scope: GrantScope<G>,
}

/// The roles that decide for a principal at `store`: those of its grants at the most specific scope
/// that reaches it, in the order given; none when no grant reaches it.
#[must_use]
pub fn effective_roles<R: Clone, G: PartialEq>(
    grants: &[ScopedGrant<R, G>],
    store: &StoreReach<'_, G>,
) -> Vec<R> {
    let reaching = || grants.iter().filter(|grant| grant.scope.reaches(store));
    let Some(level) = reaching().map(|grant| grant.scope.specificity()).max() else {
        return Vec::new();
    };
    reaching()
        .filter(|grant| grant.scope.specificity() == level)
        .map(|grant| grant.role.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::locale::CountryCode;
    use pos_proto::ulid::Ulid;
    use proptest::prelude::*;

    use super::{GrantScope, ScopedGrant, StoreReach, effective_roles};

    fn tenant(n: u128) -> TenantId {
        TenantId::new(Ulid::from_u128(n))
    }

    fn store_id(n: u128) -> StoreId {
        StoreId::new(Ulid::from_u128(n))
    }

    fn grant(role: &'static str, scope: GrantScope<u32>) -> ScopedGrant<&'static str, u32> {
        ScopedGrant { role, scope }
    }

    /// A Vietnamese store (1) of tenant 1 in groups 10 and 11.
    fn vietnamese_store() -> StoreReach<'static, u32> {
        StoreReach {
            tenant_id: tenant(1),
            country: Some(CountryCode::VN),
            store_groups: &[10, 11],
            store_id: store_id(1),
        }
    }

    #[test]
    fn the_most_specific_scope_that_reaches_the_store_decides() {
        let store = vietnamese_store();
        let grants = [
            grant("viewer", GrantScope::Tenant(tenant(1))),
            grant(
                "country_manager",
                GrantScope::Country(tenant(1), CountryCode::VN),
            ),
            grant("store_cashier", GrantScope::Store(store_id(1))),
        ];
        assert_eq!(effective_roles(&grants, &store), ["store_cashier"]);
        let elsewhere = StoreReach {
            store_id: store_id(2),
            ..store
        };
        assert_eq!(effective_roles(&grants, &elsewhere), ["country_manager"]);
    }

    #[test]
    fn grants_at_the_same_scope_add_up_and_none_reaching_is_nothing() {
        let store = vietnamese_store();
        let grants = [
            grant("branch_a", GrantScope::StoreGroup(10)),
            grant("branch_b", GrantScope::StoreGroup(11)),
            grant("other", GrantScope::StoreGroup(12)),
            grant("admin", GrantScope::Platform),
        ];
        assert_eq!(effective_roles(&grants, &store), ["branch_a", "branch_b"]);
        let japanese = [grant(
            "country_manager",
            GrantScope::Country(tenant(1), CountryCode::JP),
        )];
        assert!(effective_roles(&japanese, &store).is_empty());
    }

    #[test]
    fn a_country_reaches_only_its_tenants_stores_that_publish_it() {
        let grants = [grant(
            "country_manager",
            GrantScope::Country(tenant(1), CountryCode::VN),
        )];
        let other_tenant = StoreReach {
            tenant_id: tenant(2),
            ..vietnamese_store()
        };
        assert!(effective_roles(&grants, &other_tenant).is_empty());
        let no_locale = StoreReach {
            country: None,
            ..vietnamese_store()
        };
        assert!(effective_roles(&grants, &no_locale).is_empty());
    }

    fn scope() -> impl Strategy<Value = GrantScope<u32>> {
        prop_oneof![
            Just(GrantScope::Platform),
            (1_u128..3).prop_map(|n| GrantScope::Tenant(tenant(n))),
            (1_u128..3, prop::bool::ANY).prop_map(|(n, vn)| {
                let country = if vn { CountryCode::VN } else { CountryCode::JP };
                GrantScope::Country(tenant(n), country)
            }),
            (10_u32..13).prop_map(GrantScope::StoreGroup),
            (1_u128..3).prop_map(|n| GrantScope::Store(store_id(n))),
        ]
    }

    proptest! {
        /// Whatever the grants: what decides all reaches the store, at one level, no reaching grant
        /// is more specific, and the answer does not depend on the order the grants are listed in.
        #[test]
        fn the_answer_is_the_top_reaching_level_whatever_the_order(
            scopes in prop::collection::vec(scope(), 0..12),
        ) {
            let store = vietnamese_store();
            let grants: Vec<ScopedGrant<usize, u32>> = scopes
                .iter()
                .enumerate()
                .map(|(role, scope)| ScopedGrant { role, scope: *scope })
                .collect();
            let decided = effective_roles(&grants, &store);
            let top = grants
                .iter()
                .filter(|grant| grant.scope.reaches(&store))
                .map(|grant| grant.scope.specificity())
                .max();
            prop_assert_eq!(decided.is_empty(), top.is_none());
            for role in &decided {
                let scope = grants.get(*role).map(|grant| grant.scope);
                prop_assert!(scope.is_some_and(|scope| scope.reaches(&store)));
                prop_assert_eq!(scope.map(|scope| scope.specificity()), top);
            }
            let mut reversed = grants.clone();
            reversed.reverse();
            let mut again = effective_roles(&reversed, &store);
            again.sort_unstable();
            let mut decided = decided;
            decided.sort_unstable();
            prop_assert_eq!(decided, again);
        }
    }
}
