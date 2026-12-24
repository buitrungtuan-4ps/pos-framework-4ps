// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Scoped grants and how a tenant's grants combine at a store
//! ([ADR-0294](../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
//! decision 2, amended by
//! [ADR-0296](../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)).
//!
//! A grant is an employee holding a role at a scope: the tenant, a country (reaching the stores
//! whose published locale names it), a store group or one store. The assignments of ADR-0158 read
//! as grants at the scope they name ([`assignment_scope`]). The platform scope, and grants held by
//! console admins and API keys, are later slices (ADR-0296 decision 5).

use core::fmt;
use core::future::Future;

use pos_core::grant_scope::GrantScope;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::{Open, WireEnum as _};
use serde::Serialize;

use crate::people::{AssignmentScope, AssignmentStoreError, EmployeeId, RoleTemplateId};
use crate::store_groups::StoreGroupId;

/// A grant's identifier, a ULID minted at creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, utoipa::ToSchema)]
pub struct GrantId(Ulid);

impl GrantId {
    /// Wraps a ULID as a grant id.
    #[must_use]
    pub const fn new(ulid: Ulid) -> Self {
        Self(ulid)
    }
}

impl fmt::Display for GrantId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

pos_proto::wire_enum! {
    /// Where a grant applies (ADR-0294 decision 2). The platform scope is a later slice
    /// (ADR-0296 decision 5), and no grant is held at `GRANT_SCOPE_UNSPECIFIED`.
    GrantScopeKind, prefix = "GRANT_SCOPE";
    /// Every store of the tenant; `scope_id` is absent.
    Tenant = "TENANT",
    /// Every store of the tenant whose published locale names the country; `scope_id` is its
    /// ISO 3166-1 alpha-2 code.
    Country = "COUNTRY",
    /// Every store the group holds; `scope_id` is the group's ULID.
    StoreGroup = "STORE_GROUP",
    /// One store; `scope_id` is its ULID.
    Store = "STORE",
}

pos_proto::wire_enum! {
    /// How a person's grants combine at a store (ADR-0296 decision 1).
    GrantResolution, prefix = "GRANT_RESOLUTION";
    /// Every grant that reaches the store adds up (ADR-0158 decision 3). The default.
    Union = "UNION",
    /// Only the grants at the most specific scope that reaches the store count, and those add up
    /// (ADR-0294 decision 2).
    MostSpecific = "MOST_SPECIFIC",
}

impl GrantResolution {
    /// What a stored token means: a tenant with none, or an unknown token, is [`Self::Union`], so
    /// nobody's rights narrow by accident.
    #[must_use]
    pub fn from_stored(token: Option<&str>) -> Self {
        match token.map(|token| Self::from_wire(&format!("GRANT_RESOLUTION_{token}"))) {
            Some(Some(Self::MostSpecific)) => Self::MostSpecific,
            _ => Self::Union,
        }
    }

    /// The token stored for it: the wire token without its prefix.
    #[must_use]
    pub fn stored(self) -> &'static str {
        match self {
            Self::MostSpecific => "MOST_SPECIFIC",
            Self::Union | Self::Unspecified => "UNION",
        }
    }
}

/// Where a grant applies, with the id that names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreGrantScope {
    /// Every store of the tenant.
    Tenant,
    /// Every store whose published locale names the country.
    Country(CountryCode),
    /// Every store the group holds.
    StoreGroup(StoreGroupId),
    /// One store.
    Store(StoreId),
}

/// Why a scope could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeRefusal {
    /// The kind is absent, unspecified or unknown.
    Kind,
    /// The id is absent where the kind needs one, present where it needs none, or malformed.
    Id,
}

impl StoreGrantScope {
    /// Reads a scope from its kind and id, as the wire and the table carry them.
    ///
    /// # Errors
    ///
    /// [`ScopeRefusal`] naming the part that is wrong.
    pub fn parse(kind: GrantScopeKind, id: Option<&str>) -> Result<Self, ScopeRefusal> {
        let ulid = || {
            id.and_then(|id| id.parse::<Ulid>().ok())
                .ok_or(ScopeRefusal::Id)
        };
        match kind {
            GrantScopeKind::Unspecified => Err(ScopeRefusal::Kind),
            GrantScopeKind::Tenant if id.is_none() => Ok(Self::Tenant),
            GrantScopeKind::Tenant => Err(ScopeRefusal::Id),
            GrantScopeKind::Country => id
                .and_then(|code| CountryCode::parse(code).ok())
                .map(Self::Country)
                .ok_or(ScopeRefusal::Id),
            GrantScopeKind::StoreGroup => Ok(Self::StoreGroup(StoreGroupId::new(ulid()?))),
            GrantScopeKind::Store => Ok(Self::Store(StoreId::new(ulid()?))),
        }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(self) -> GrantScopeKind {
        match self {
            Self::Tenant => GrantScopeKind::Tenant,
            Self::Country(_) => GrantScopeKind::Country,
            Self::StoreGroup(_) => GrantScopeKind::StoreGroup,
            Self::Store(_) => GrantScopeKind::Store,
        }
    }

    /// The id beside the kind: the country code, the group or the store; `None` for the tenant.
    #[must_use]
    pub fn scope_id(self) -> Option<String> {
        match self {
            Self::Tenant => None,
            Self::Country(code) => Some(code.as_str().to_owned()),
            Self::StoreGroup(group) => Some(group.to_string()),
            Self::Store(store) => Some(store.to_string()),
        }
    }

    /// The scope as `pos-core`'s resolution rule reads it.
    #[must_use]
    pub const fn in_core(self, tenant_id: TenantId) -> GrantScope<StoreGroupId> {
        match self {
            Self::Tenant => GrantScope::Tenant(tenant_id),
            Self::Country(code) => GrantScope::Country(tenant_id, code),
            Self::StoreGroup(group) => GrantScope::StoreGroup(group),
            Self::Store(store) => GrantScope::Store(store),
        }
    }
}

/// The scope an assignment reads as (ADR-0296 decision 2).
#[must_use]
pub const fn assignment_scope(scope: AssignmentScope) -> StoreGrantScope {
    match scope {
        AssignmentScope::Store(store) => StoreGrantScope::Store(store),
        AssignmentScope::StoreGroup(group) => StoreGrantScope::StoreGroup(group),
        AssignmentScope::Tenant => StoreGrantScope::Tenant,
    }
}

/// An employee's grant of a role at a scope, as listed. Ids only, never a name (ADR-0070).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Grant {
    /// The grant id.
    pub grant_id: GrantId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The employee who holds it.
    pub employee_id: EmployeeId,
    /// The role it grants.
    pub role_template_id: RoleTemplateId,
    /// Where it applies.
    pub scope_kind: Open<GrantScopeKind>,
    /// The country code, store group or store it names; absent for the tenant.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub scope_id: Option<String>,
    /// The id of the admin who granted it.
    pub created_by: String,
}

impl Grant {
    /// Its scope, read back from the kind and id it carries; `None` for a row this build cannot
    /// read, which then reaches no store.
    #[must_use]
    pub fn scope(&self) -> Option<StoreGrantScope> {
        StoreGrantScope::parse(self.scope_kind.known(), self.scope_id.as_deref()).ok()
    }
}

/// A grant to create.
#[derive(Debug, Clone)]
pub struct NewGrant {
    /// The minted id.
    pub grant_id: GrantId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The employee who will hold it.
    pub employee_id: EmployeeId,
    /// The role.
    pub role_template_id: RoleTemplateId,
    /// Where.
    pub scope: StoreGrantScope,
    /// The admin granting it.
    pub created_by: String,
}

impl NewGrant {
    /// The grant as listed once written.
    #[must_use]
    pub fn listed(&self) -> Grant {
        Grant {
            grant_id: self.grant_id,
            tenant_id: self.tenant_id,
            employee_id: self.employee_id,
            role_template_id: self.role_template_id,
            scope_kind: Open::from_known(self.scope.kind()),
            scope_id: self.scope.scope_id(),
            created_by: self.created_by.clone(),
        }
    }
}

/// Persists and reads grants and the tenant's grant resolution (migration 0118). The supertrait of
/// [`AssignmentStore`](crate::people::AssignmentStore): one store holds both, as `PostgresPeople`
/// does, and its errors are the assignment store's.
pub trait GrantStore {
    /// Grants an employee a role at a scope
    /// ([ADR-0296](../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)).
    /// Grants sit beside the assignments in the same store: the compiler reads both as one set.
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError::AlreadyAssigned`] when the employee already holds that role at that
    /// scope, which writes nothing; [`AssignmentStoreError`] of the other kind if the write fails.
    fn grant(
        &self,
        grant: &NewGrant,
    ) -> impl Future<Output = Result<(), AssignmentStoreError>> + Send;

    /// The tenant's active grants, oldest first: every one, or one employee's.
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError`] if the read fails.
    fn list_grants(
        &self,
        tenant: TenantId,
        employee_id: Option<EmployeeId>,
    ) -> impl Future<Output = Result<Vec<Grant>, AssignmentStoreError>> + Send;

    /// The active grants that reach a store: its own, its groups', the tenant's, and its country's
    /// when `country`, the store's published one, is given.
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError`] if the read fails.
    fn list_grants_for_store(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        country: Option<CountryCode>,
    ) -> impl Future<Output = Result<Vec<Grant>, AssignmentStoreError>> + Send;

    /// One active grant, or `None` (a revoked one included).
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError`] if the read fails.
    fn get_grant(
        &self,
        tenant: TenantId,
        grant_id: GrantId,
    ) -> impl Future<Output = Result<Option<Grant>, AssignmentStoreError>> + Send;

    /// Revokes an active grant, recording the admin who did. Whether one was revoked.
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError`] if the write fails.
    fn revoke_grant(
        &self,
        tenant: TenantId,
        grant_id: GrantId,
        revoked_by: &str,
    ) -> impl Future<Output = Result<bool, AssignmentStoreError>> + Send;

    /// How the tenant's grants combine at a store: [`GrantResolution::Union`] until it chooses.
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError`] if the read fails.
    fn grant_resolution(
        &self,
        tenant: TenantId,
    ) -> impl Future<Output = Result<GrantResolution, AssignmentStoreError>> + Send;

    /// Records how the tenant's grants combine, and the admin who chose it.
    ///
    /// # Errors
    ///
    /// [`AssignmentStoreError`] if the write fails.
    fn set_grant_resolution(
        &self,
        tenant: TenantId,
        resolution: GrantResolution,
        updated_by: &str,
    ) -> impl Future<Output = Result<(), AssignmentStoreError>> + Send;
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::StoreId;
    use pos_proto::locale::CountryCode;
    use pos_proto::ulid::Ulid;

    use super::{GrantResolution, GrantScopeKind, ScopeRefusal, StoreGrantScope};
    use crate::store_groups::StoreGroupId;

    #[test]
    fn each_scope_reads_back_from_its_kind_and_id() {
        let scopes = [
            StoreGrantScope::Tenant,
            StoreGrantScope::Country(CountryCode::VN),
            StoreGrantScope::StoreGroup(StoreGroupId::new(Ulid::from_u128(7))),
            StoreGrantScope::Store(StoreId::new(Ulid::from_u128(8))),
        ];
        for scope in scopes {
            let id = scope.scope_id();
            assert_eq!(
                StoreGrantScope::parse(scope.kind(), id.as_deref()),
                Ok(scope)
            );
        }
    }

    #[test]
    fn a_scope_without_its_id_or_with_a_stray_one_is_refused() {
        assert_eq!(
            StoreGrantScope::parse(GrantScopeKind::Store, None),
            Err(ScopeRefusal::Id)
        );
        assert_eq!(
            StoreGrantScope::parse(GrantScopeKind::Tenant, Some("VN")),
            Err(ScopeRefusal::Id)
        );
        assert_eq!(
            StoreGrantScope::parse(GrantScopeKind::Country, Some("Vietnam")),
            Err(ScopeRefusal::Id)
        );
        assert_eq!(
            StoreGrantScope::parse(GrantScopeKind::Unspecified, None),
            Err(ScopeRefusal::Kind)
        );
    }

    #[test]
    fn a_tenant_that_never_chose_resolves_by_union() {
        assert_eq!(GrantResolution::from_stored(None), GrantResolution::Union);
        assert_eq!(
            GrantResolution::from_stored(Some("SOMETHING_NEW")),
            GrantResolution::Union
        );
        assert_eq!(
            GrantResolution::from_stored(Some(GrantResolution::MostSpecific.stored())),
            GrantResolution::MostSpecific
        );
    }
}
