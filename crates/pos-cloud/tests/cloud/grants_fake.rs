// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The grants half of the in-memory assignment store (ADR-0296): what `PostgresPeople` keeps in
//! `grants` and `tenant_grant_resolution` (migration 0118), as plain lists.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use pos_cloud::people::{AssignmentStoreError, EmployeeId};
use pos_cloud_people::grants::{
    Grant, GrantId, GrantResolution, GrantStore, NewGrant, StoreGrantScope,
};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;

use super::{FakeAssignments, FakePeople, FakeStoreGroups};

/// Grants as `(grant, revoked)`, oldest first, and each tenant's chosen resolution.
#[derive(Clone, Default)]
pub(crate) struct FakeGrants {
    rows: Arc<Mutex<Vec<(Grant, bool)>>>,
    resolution: Arc<Mutex<BTreeMap<TenantId, GrantResolution>>>,
}

impl FakeGrants {
    fn active(&self, tenant: TenantId, keep: impl Fn(&Grant) -> bool) -> Vec<Grant> {
        self.rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|(grant, revoked)| !revoked && grant.tenant_id == tenant && keep(grant))
            .map(|(grant, _)| grant.clone())
            .collect()
    }

    pub(crate) fn grant(&self, grant: &NewGrant) -> Result<(), AssignmentStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        let listed = grant.listed();
        // The adapter's partial unique index: one active grant per person, role and scope.
        if rows.iter().any(|(row, revoked)| {
            !revoked
                && row.tenant_id == listed.tenant_id
                && row.employee_id == listed.employee_id
                && row.role_template_id == listed.role_template_id
                && row.scope() == listed.scope()
        }) {
            return Err(AssignmentStoreError::AlreadyAssigned(
                "the employee already holds that role there".to_owned(),
            ));
        }
        rows.push((listed, false));
        Ok(())
    }

    pub(crate) fn list(&self, tenant: TenantId, employee_id: Option<EmployeeId>) -> Vec<Grant> {
        self.active(tenant, |grant| {
            employee_id.is_none_or(|id| grant.employee_id == id)
        })
    }

    pub(crate) fn list_for_store(
        &self,
        groups: &FakeStoreGroups,
        tenant: TenantId,
        store_id: StoreId,
        country: Option<CountryCode>,
    ) -> Vec<Grant> {
        let members = groups.members.lock().expect("lock").clone();
        self.active(tenant, |grant| match grant.scope() {
            Some(StoreGrantScope::Tenant) => true,
            Some(StoreGrantScope::Country(code)) => Some(code) == country,
            Some(StoreGrantScope::StoreGroup(group)) => members
                .get(&(tenant, group))
                .is_some_and(|stores| stores.contains(&store_id)),
            Some(StoreGrantScope::Store(at)) => at == store_id,
            None => false,
        })
    }

    pub(crate) fn get(&self, tenant: TenantId, grant_id: GrantId) -> Option<Grant> {
        self.active(tenant, |grant| grant.grant_id == grant_id)
            .into_iter()
            .next()
    }

    pub(crate) fn revoke(&self, tenant: TenantId, grant_id: GrantId) -> bool {
        let mut rows = self.rows.lock().expect("lock");
        let found = rows.iter_mut().find(|(grant, revoked)| {
            !*revoked && grant.tenant_id == tenant && grant.grant_id == grant_id
        });
        found.map(|(_, revoked)| *revoked = true).is_some()
    }

    pub(crate) fn resolution(&self, tenant: TenantId) -> GrantResolution {
        self.resolution
            .lock()
            .expect("lock")
            .get(&tenant)
            .copied()
            .unwrap_or(GrantResolution::Union)
    }

    pub(crate) fn set_resolution(&self, tenant: TenantId, resolution: GrantResolution) {
        self.resolution
            .lock()
            .expect("lock")
            .insert(tenant, resolution);
    }
}

impl GrantStore for FakeAssignments {
    async fn grant(&self, grant: &NewGrant) -> Result<(), AssignmentStoreError> {
        self.grants.grant(grant)
    }
    async fn list_grants(
        &self,
        tenant: TenantId,
        employee_id: Option<EmployeeId>,
    ) -> Result<Vec<Grant>, AssignmentStoreError> {
        Ok(self.grants.list(tenant, employee_id))
    }
    async fn list_grants_for_store(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        country: Option<CountryCode>,
    ) -> Result<Vec<Grant>, AssignmentStoreError> {
        Ok(self
            .grants
            .list_for_store(&self.groups, tenant, store_id, country))
    }
    async fn get_grant(
        &self,
        tenant: TenantId,
        grant_id: GrantId,
    ) -> Result<Option<Grant>, AssignmentStoreError> {
        Ok(self.grants.get(tenant, grant_id))
    }
    async fn revoke_grant(
        &self,
        tenant: TenantId,
        grant_id: GrantId,
        revoked_by: &str,
    ) -> Result<bool, AssignmentStoreError> {
        let _ = revoked_by;
        Ok(self.grants.revoke(tenant, grant_id))
    }
    async fn grant_resolution(
        &self,
        tenant: TenantId,
    ) -> Result<GrantResolution, AssignmentStoreError> {
        Ok(self.grants.resolution(tenant))
    }
    async fn set_grant_resolution(
        &self,
        tenant: TenantId,
        resolution: GrantResolution,
        updated_by: &str,
    ) -> Result<(), AssignmentStoreError> {
        let _ = updated_by;
        self.grants.set_resolution(tenant, resolution);
        Ok(())
    }
}

/// The roster's grants are its assignment store's, as `PostgresPeople` holds both.
impl GrantStore for FakePeople {
    async fn grant(&self, grant: &NewGrant) -> Result<(), AssignmentStoreError> {
        self.assignments.grant(grant).await
    }
    async fn list_grants(
        &self,
        tenant: TenantId,
        employee_id: Option<EmployeeId>,
    ) -> Result<Vec<Grant>, AssignmentStoreError> {
        self.assignments.list_grants(tenant, employee_id).await
    }
    async fn list_grants_for_store(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        country: Option<CountryCode>,
    ) -> Result<Vec<Grant>, AssignmentStoreError> {
        self.assignments
            .list_grants_for_store(tenant, store_id, country)
            .await
    }
    async fn get_grant(
        &self,
        tenant: TenantId,
        grant_id: GrantId,
    ) -> Result<Option<Grant>, AssignmentStoreError> {
        self.assignments.get_grant(tenant, grant_id).await
    }
    async fn revoke_grant(
        &self,
        tenant: TenantId,
        grant_id: GrantId,
        revoked_by: &str,
    ) -> Result<bool, AssignmentStoreError> {
        self.assignments
            .revoke_grant(tenant, grant_id, revoked_by)
            .await
    }
    async fn grant_resolution(
        &self,
        tenant: TenantId,
    ) -> Result<GrantResolution, AssignmentStoreError> {
        self.assignments.grant_resolution(tenant).await
    }
    async fn set_grant_resolution(
        &self,
        tenant: TenantId,
        resolution: GrantResolution,
        updated_by: &str,
    ) -> Result<(), AssignmentStoreError> {
        self.assignments
            .set_grant_resolution(tenant, resolution, updated_by)
            .await
    }
}
