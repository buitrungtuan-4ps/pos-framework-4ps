// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory employee store (ADR-0070).

use std::sync::{Arc, Mutex};

use pos_cloud::paging::{Page, PageRequest};
use pos_cloud::people::{
    Employee, EmployeeId, EmployeeListFilter, EmployeeSort, EmployeeStore, EmployeeStoreError,
    EmployeeUpdate, NewEmployee,
};
use pos_cloud::registry::EntityStatus;
use pos_cloud::version::{UpdateOutcome, Version, Versioned};
use pos_proto::ids::TenantId;

/// The employee store as an in-memory list — the binary writes a tenant-scoped table, but the seam
/// (create / list / get / update / set-or-reset PIN) is the same code here. The PIN is held only as
/// the opaque hash the caller passed, and never returned by a read — only whether one is set.
#[derive(Clone, Default)]
pub(crate) struct FakeEmployees {
    pub(crate) rows: Arc<Mutex<Vec<FakeEmployeeRow>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeEmployees {
    /// The next version, as the store-postgres adapter's `xmin::text` is: a token, not a number the
    /// caller may reason about.
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }
}

#[derive(Clone)]
pub(crate) struct FakeEmployeeRow {
    employee_id: EmployeeId,
    tenant_id: TenantId,
    pub(crate) code: String,
    name: String,
    pub(crate) status: EntityStatus,
    pin_phc: Option<String>,
    version: Version,
}

impl FakeEmployeeRow {
    fn view(&self) -> Versioned<Employee> {
        Versioned::new(
            Employee {
                employee_id: self.employee_id,
                tenant_id: self.tenant_id,
                code: self.code.clone(),
                name: self.name.clone(),
                status: self.status,
                has_pin: self.pin_phc.is_some(),
                masked: self.code == self.employee_id.to_string(),
            },
            self.version.clone(),
        )
    }
}

impl EmployeeStore for FakeEmployees {
    async fn create(&self, employee: &NewEmployee) -> Result<Version, EmployeeStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        if rows
            .iter()
            .any(|row| row.tenant_id == employee.tenant_id && row.code == employee.code)
        {
            return Err(EmployeeStoreError::CodeInUse);
        }
        rows.push(FakeEmployeeRow {
            employee_id: employee.employee_id,
            tenant_id: employee.tenant_id,
            code: employee.code.clone(),
            name: employee.name.clone(),
            status: EntityStatus::Active,
            pin_phc: None,
            version: version.clone(),
        });
        Ok(version)
    }

    async fn list(&self, tenant: TenantId) -> Result<Vec<Versioned<Employee>>, EmployeeStoreError> {
        let mut rows: Vec<Versioned<Employee>> = self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.tenant_id == tenant)
            .map(FakeEmployeeRow::view)
            .collect();
        rows.reverse(); // stored oldest-first; the read is newest-first.
        Ok(rows)
    }

    async fn list_page(
        &self,
        tenant: TenantId,
        page: PageRequest,
        filter: &EmployeeListFilter,
    ) -> Result<Page<Versioned<Employee>>, EmployeeStoreError> {
        // Filter, then order, then window — the order the adapter's `WHERE … ORDER BY … LIMIT …
        // OFFSET` applies, and each step has to happen where it does. Windowing before ordering
        // would leave every page holding the rows it already held; filtering after the window would
        // make `total` count the roster instead of the match.
        let needle = filter.search.as_ref().map(|text| text.to_lowercase());
        let mut matched: Vec<Versioned<Employee>> = self
            .list(tenant)
            .await?
            .into_iter()
            .filter(|row| {
                needle.as_ref().is_none_or(|needle| {
                    row.record.name.to_lowercase().contains(needle)
                        || row.record.code.to_lowercase().contains(needle)
                })
            })
            .collect();
        // `list` already hands them back newest-first, so `Newest` is a no-op here. Every order ends
        // in the employee id, matching the adapter's tiebreaker: without it two rows sharing a name
        // could land on two pages or on neither.
        match filter.sort {
            EmployeeSort::Newest => {}
            EmployeeSort::Name => matched.sort_by(|a, b| {
                a.record
                    .name
                    .cmp(&b.record.name)
                    .then_with(|| a.record.employee_id.cmp(&b.record.employee_id))
            }),
            EmployeeSort::Code => matched.sort_by(|a, b| {
                a.record
                    .code
                    .cmp(&b.record.code)
                    .then_with(|| a.record.employee_id.cmp(&b.record.employee_id))
            }),
        }
        if filter.descending {
            matched.reverse();
        }
        let total = u32::try_from(matched.len()).unwrap_or(u32::MAX);
        let items = matched
            .into_iter()
            .skip(page.offset() as usize)
            .take(page.limit() as usize)
            .collect();
        Ok(Page::new(items, total))
    }

    async fn get(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
    ) -> Result<Option<Versioned<Employee>>, EmployeeStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.tenant_id == tenant && row.employee_id == employee_id)
            .map(FakeEmployeeRow::view))
    }

    async fn update(
        &self,
        employee: &EmployeeUpdate,
        expected: &Version,
    ) -> Result<UpdateOutcome, EmployeeStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.tenant_id == employee.tenant_id && row.employee_id == employee.employee_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.version != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.name.clone_from(&employee.name);
        row.status = employee.status;
        // As the adapter does (ADR-0362 decision 1).
        row.pin_phc = row
            .pin_phc
            .take()
            .filter(|_| employee.status == EntityStatus::Active);
        row.version = version.clone();
        Ok(UpdateOutcome::Updated(version))
    }

    async fn set_pin(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
        pin_phc: &str,
    ) -> Result<bool, EmployeeStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.tenant_id == tenant
                && row.employee_id == employee_id
                && row.status == EntityStatus::Active
        }) else {
            return Ok(false);
        };
        row.pin_phc = Some(pin_phc.to_owned());
        // Moves the row's version, as the adapter's `UPDATE` moves `xmin` (ADR-0094).
        row.version = version;
        Ok(true)
    }

    async fn pin_phc(
        &self,
        tenant: TenantId,
        employee_id: EmployeeId,
    ) -> Result<Option<String>, EmployeeStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.tenant_id == tenant && row.employee_id == employee_id)
            .and_then(|row| row.pin_phc.clone()))
    }
}
