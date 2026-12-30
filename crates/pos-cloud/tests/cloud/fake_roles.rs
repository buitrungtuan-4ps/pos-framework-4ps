// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory role template and assignment stores (ADR-0070).

use std::sync::{Arc, Mutex};

use pos_cloud::people::{
    Assignment, AssignmentId, AssignmentScope, AssignmentStore, AssignmentStoreError, EmployeeId,
    NewAssignment, NewRoleTemplate, RoleTemplate, RoleTemplateId, RoleTemplateStore,
    RoleTemplateStoreError, RoleTemplateUpdate,
};
use pos_cloud::registry::EntityStatus;
use pos_cloud::store_groups::StoreGroupId;
use pos_cloud::version::{UpdateOutcome, Version, Versioned};
use pos_proto::ids::{StoreId, TenantId};

use crate::{FakeStoreGroups, grants_fake};

/// The role-template store as an in-memory list — the same seam the binary implements over a
/// tenant-scoped table. Roles are archived, never removed.
#[derive(Clone, Default)]
pub(crate) struct FakeRoleTemplates {
    pub(crate) rows: Arc<Mutex<Vec<Versioned<RoleTemplate>>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeRoleTemplates {
    /// The next version, as the store-postgres adapter's `xmin::text` is: a token, not a number the
    /// caller may reason about.
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }
}

impl RoleTemplateStore for FakeRoleTemplates {
    async fn create(&self, template: &NewRoleTemplate) -> Result<Version, RoleTemplateStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        if rows.iter().any(|row| {
            row.record.tenant_id == template.tenant_id && row.record.name == template.name
        }) {
            return Err(RoleTemplateStoreError::NameInUse);
        }
        rows.push(Versioned::new(
            RoleTemplate {
                role_template_id: template.role_template_id,
                tenant_id: template.tenant_id,
                name: template.name.clone(),
                permissions: template.permissions.clone(),
                permissions_with_approval: template.permissions_with_approval.clone(),
                discount_ceiling_minor: template.discount_ceiling_minor,
                discount_ceilings: template.discount_ceilings.clone(),
                status: EntityStatus::Active,
                standard_role: None,
            },
            version.clone(),
        ));
        Ok(version)
    }

    async fn list(
        &self,
        tenant: TenantId,
    ) -> Result<Vec<Versioned<RoleTemplate>>, RoleTemplateStoreError> {
        let mut rows: Vec<Versioned<RoleTemplate>> = self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.record.tenant_id == tenant)
            .cloned()
            .collect();
        rows.reverse();
        Ok(rows)
    }

    async fn get(
        &self,
        tenant: TenantId,
        role_template_id: RoleTemplateId,
    ) -> Result<Option<Versioned<RoleTemplate>>, RoleTemplateStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|row| {
                row.record.tenant_id == tenant && row.record.role_template_id == role_template_id
            })
            .cloned())
    }

    async fn update(
        &self,
        template: &RoleTemplateUpdate,
        expected: &Version,
    ) -> Result<UpdateOutcome, RoleTemplateStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        let taken = rows.iter().any(|row| {
            row.record.tenant_id == template.tenant_id
                && row.record.role_template_id != template.role_template_id
                && row.record.name == template.name
        });
        let Some(row) = rows.iter_mut().find(|row| {
            row.record.tenant_id == template.tenant_id
                && row.record.role_template_id == template.role_template_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        if taken {
            return Err(RoleTemplateStoreError::NameInUse);
        }
        row.record.name.clone_from(&template.name);
        row.record.permissions.clone_from(&template.permissions);
        row.record
            .permissions_with_approval
            .clone_from(&template.permissions_with_approval);
        row.record.discount_ceiling_minor = template.discount_ceiling_minor;
        if let Some(ceilings) = &template.discount_ceilings {
            row.record.discount_ceilings.clone_from(ceilings);
        }
        row.record.status = template.status;
        row.etag = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }
}

/// The assignment store as an in-memory list — the same seam the binary implements. An assignment is
/// removed (offboarding), not archived.
///
/// A group assignment reaches the stores `groups` holds when it is read, as the adapter's join on
/// `store_group_members` does, so a test that hands the same [`FakeStoreGroups`] to the group routes
/// ([`FakePeople::over`]) sees a membership change move who works where.
#[derive(Clone, Default)]
pub(crate) struct FakeAssignments {
    pub(crate) rows: Arc<Mutex<Vec<Assignment>>>,
    pub(crate) groups: FakeStoreGroups,
    pub(crate) grants: grants_fake::FakeGrants,
}

impl FakeAssignments {
    /// The rows of `tenant` that `keep` selects, in the order they were written.
    fn select(&self, tenant: TenantId, keep: impl Fn(&Assignment) -> bool) -> Vec<Assignment> {
        self.rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.tenant_id == tenant && keep(row))
            .cloned()
            .collect()
    }
}

impl AssignmentStore for FakeAssignments {
    async fn assign(&self, assignment: &NewAssignment) -> Result<(), AssignmentStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        // One per person and store, per person and group, and tenant-wide: the adapter's unique
        // indexes, one per scope.
        if rows.iter().any(|row| {
            row.tenant_id == assignment.tenant_id
                && row.employee_id == assignment.employee_id
                && row.scope == assignment.scope
        }) {
            return Err(AssignmentStoreError::AlreadyAssigned(
                "the employee is already assigned there".to_owned(),
            ));
        }
        rows.push(Assignment {
            assignment_id: assignment.assignment_id,
            tenant_id: assignment.tenant_id,
            employee_id: assignment.employee_id,
            scope: assignment.scope,
            role_template_id: assignment.role_template_id,
            // Stored unresolved: this fake holds only assignments, so it has no roster to join
            // against — exactly the state the adapter's `LEFT JOIN` reports when no employee row
            // matches. `FakePeople`, which holds all three seams, is where the resolution happens.
            employee_name: None,
            employee_code: None,
        });
        Ok(())
    }

    async fn list_for_store(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        let member_of: Vec<StoreGroupId> = self
            .groups
            .members
            .lock()
            .expect("lock")
            .iter()
            .filter(|((owner, _), stores)| *owner == tenant && stores.contains(&store_id))
            .map(|((_, group_id), _)| *group_id)
            .collect();
        Ok(self.select(tenant, |row| match row.scope {
            AssignmentScope::Store(at) => at == store_id,
            AssignmentScope::StoreGroup(group_id) => member_of.contains(&group_id),
            AssignmentScope::Tenant => true,
        }))
    }

    async fn list_for_group(
        &self,
        tenant: TenantId,
        store_group_id: StoreGroupId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        Ok(self.select(tenant, |row| {
            row.scope == AssignmentScope::StoreGroup(store_group_id)
        }))
    }

    async fn list_tenant_wide(
        &self,
        tenant: TenantId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        Ok(self.select(tenant, |row| row.scope == AssignmentScope::Tenant))
    }

    async fn list_for_employee(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        Ok(self.select(tenant, |row| row.employee_id == employee_id))
    }

    async fn list_for_role(
        &self,
        tenant: TenantId,
        role_template_id: RoleTemplateId,
    ) -> Result<Vec<Assignment>, AssignmentStoreError> {
        Ok(self.select(tenant, |row| row.role_template_id == role_template_id))
    }

    async fn get(
        &self,
        tenant: TenantId,
        assignment_id: AssignmentId,
    ) -> Result<Option<Assignment>, AssignmentStoreError> {
        Ok(self
            .select(tenant, |row| row.assignment_id == assignment_id)
            .into_iter()
            .next())
    }

    async fn remove(
        &self,
        tenant: TenantId,
        assignment_id: AssignmentId,
    ) -> Result<bool, AssignmentStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        let before = rows.len();
        rows.retain(|row| !(row.tenant_id == tenant && row.assignment_id == assignment_id));
        Ok(rows.len() != before)
    }
}
