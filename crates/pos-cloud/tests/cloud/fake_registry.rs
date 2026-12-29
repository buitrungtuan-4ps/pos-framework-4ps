// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory organisation registry (ADR-0065), and the applications its tests run on.

use std::sync::{Arc, Mutex};

use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::paging::{Page, PageRequest};
use pos_cloud::registry::{
    BrandRecord, DeviceRecord, EntityStatus, RegistryStore, RegistryStoreError, StoreRecord,
    StoreSort, TenantRecord,
};
use pos_cloud::version::{UpdateOutcome, Version, Versioned};
use pos_cloud_api::paged::ListFilter;
use pos_proto::ids::{StoreId, TenantId};

use crate::{FakeAdmin, FakeConfigTrees, FakePeople, registry_app_over, starting_settings_over};

/// The registry as four flat lists, mirroring how the real tables read and scope by tenant.
///
/// Each row carries the [`Version`] it is at, minted from one shared counter — the fake's stand-in
/// for Postgres's `xmin` (ADR-0094). The point is not to imitate `xmin`'s shape but to satisfy the
/// same contract: a version that changes on every successful update, and an update that applies
/// only when the caller's version still matches. That is what lets the `412` path be proven in the
/// in-process suite on every pull request, where no database is running.
#[derive(Clone, Default)]
pub(crate) struct FakeRegistry {
    tenants: Arc<Mutex<Vec<Versioned<TenantRecord>>>>,
    pub(crate) brands: Arc<Mutex<Vec<Versioned<BrandRecord>>>>,
    pub(crate) stores: Arc<Mutex<Vec<Versioned<StoreRecord>>>>,
    devices: Arc<Mutex<Vec<Versioned<DeviceRecord>>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeRegistry {
    /// The next version, as the store-postgres adapter's `xmin::text` is: a token, not a number the
    /// caller may reason about.
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }
}

/// The rows of `page` out of every row that matched, and how many did.
pub(crate) fn window<T>(matched: Vec<T>, page: PageRequest) -> Page<T> {
    let total = u32::try_from(matched.len()).expect("a test's rows");
    let rows = matched.into_iter().skip(page.offset() as usize);
    Page::new(rows.take(page.limit() as usize).collect(), total)
}

impl RegistryStore for FakeRegistry {
    async fn create_tenant(&self, tenant: &TenantRecord) -> Result<Version, RegistryStoreError> {
        let version = self.mint();
        self.tenants
            .lock()
            .expect("lock")
            .push(Versioned::new(tenant.clone(), version.clone()));
        Ok(version)
    }

    async fn list_tenants(&self) -> Result<Vec<Versioned<TenantRecord>>, RegistryStoreError> {
        Ok(self.tenants.lock().expect("lock").clone())
    }

    async fn update_tenant(
        &self,
        tenant: &TenantRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        let version = self.mint();
        let mut rows = self.tenants.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.tenant_id == tenant.tenant_id {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&tenant.name);
                row.record.status = tenant.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
    }

    async fn create_brand(&self, brand: &BrandRecord) -> Result<Version, RegistryStoreError> {
        let version = self.mint();
        self.brands
            .lock()
            .expect("lock")
            .push(Versioned::new(brand.clone(), version.clone()));
        Ok(version)
    }

    async fn list_brands(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<BrandRecord>>, RegistryStoreError> {
        Ok(self
            .brands
            .lock()
            .expect("lock")
            .iter()
            .filter(|brand| brand.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn update_brand(
        &self,
        brand: &BrandRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        let version = self.mint();
        let mut rows = self.brands.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.brand_id == brand.brand_id && row.record.tenant_id == brand.tenant_id {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&brand.name);
                row.record.status = brand.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
    }

    async fn create_store(&self, store: &StoreRecord) -> Result<Version, RegistryStoreError> {
        let version = self.mint();
        self.stores
            .lock()
            .expect("lock")
            .push(Versioned::new(store.clone(), version.clone()));
        Ok(version)
    }

    async fn list_stores(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<StoreRecord>>, RegistryStoreError> {
        Ok(self
            .stores
            .lock()
            .expect("lock")
            .iter()
            .filter(|store| store.record.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn list_stores_page(
        &self,
        tenant_id: TenantId,
        page: PageRequest,
        filter: &ListFilter<StoreSort>,
    ) -> Result<Page<Versioned<StoreRecord>>, RegistryStoreError> {
        let mut stores = self.list_stores(tenant_id).await?;
        let needle = filter.search.clone().unwrap_or_default().to_lowercase();
        stores.retain(|store| store.record.name.to_lowercase().contains(&needle));
        if filter.sort == StoreSort::Name {
            stores.sort_by(|a, b| a.record.name.cmp(&b.record.name));
        }
        if filter.descending {
            stores.reverse();
        }
        Ok(window(stores, page))
    }

    async fn update_store(
        &self,
        store: &StoreRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        let version = self.mint();
        let mut rows = self.stores.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.store_id == store.store_id && row.record.tenant_id == store.tenant_id {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&store.name);
                row.record.brand_id = store.brand_id;
                row.record.status = store.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
    }

    async fn create_device(&self, device: &DeviceRecord) -> Result<Version, RegistryStoreError> {
        let version = self.mint();
        self.devices
            .lock()
            .expect("lock")
            .push(Versioned::new(device.clone(), version.clone()));
        Ok(version)
    }

    async fn list_devices(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
    ) -> Result<Vec<Versioned<DeviceRecord>>, RegistryStoreError> {
        Ok(self
            .devices
            .lock()
            .expect("lock")
            .iter()
            .filter(|device| {
                device.record.tenant_id == tenant_id && device.record.store_id == store_id
            })
            .cloned()
            .collect())
    }

    async fn update_device(
        &self,
        device: &DeviceRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        let version = self.mint();
        let mut rows = self.devices.lock().expect("lock");
        for row in rows.iter_mut() {
            if row.record.device_id == device.device_id && row.record.tenant_id == device.tenant_id
            {
                if &row.etag != expected {
                    return Ok(UpdateOutcome::VersionMismatch);
                }
                row.record.name.clone_from(&device.name);
                row.record.kind.clone_from(&device.kind);
                row.record.status = device.status;
                row.etag = version.clone();
                return Ok(UpdateOutcome::Updated(version));
            }
        }
        Ok(UpdateOutcome::NotFound)
    }
}

/// The main router (for `/admin/login`) and the registry sub-router, sharing one admin store —
/// production's `merge`, in a test. Audit is a no-op here; the emission path is asserted by
/// [`registry_app_with_audit`].
pub(crate) fn registry_app(admin: FakeAdmin, registry: FakeRegistry) -> axum::Router {
    registry_app_with_audit(admin, registry, Arc::new(NoopAuditRecorder))
}

/// As [`registry_app`], but with a caller-supplied audit recorder so a test can assert that a
/// registry write records to the audit trail (ADR-0069).
pub(crate) fn registry_app_with_audit(
    admin: FakeAdmin,
    registry: FakeRegistry,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    registry_app_over_people(admin, registry, FakePeople::default(), audit)
}

/// As [`registry_app_with_audit`], over a people store the test keeps a handle on, so it can read
/// the roles a new tenant starts with (ADR-0158).
pub(crate) fn registry_app_over_people(
    admin: FakeAdmin,
    registry: FakeRegistry,
    people: FakePeople,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let config_trees = FakeConfigTrees::default();
    let starting_settings = starting_settings_over(&registry, &config_trees);
    registry_app_over(
        admin,
        registry,
        people,
        config_trees,
        audit,
        starting_settings,
    )
}

/// Seeds a store into the registry at `status`, so the batch's protective check has something to
/// read. A membership row for a store the registry never heard of is the third case, and the
/// fake's absence of a row is exactly how it arises in production.
pub(crate) fn seed_store(
    registry: &FakeRegistry,
    tenant_id: TenantId,
    store_id: StoreId,
    active: bool,
) {
    let version = Version::new(format!("{}", store_id.as_ulid().to_u128()));
    registry.stores.lock().expect("lock").push(Versioned::new(
        StoreRecord {
            store_id,
            tenant_id,
            brand_id: None,
            name: format!("Store {}", store_id.as_ulid()),
            status: if active {
                EntityStatus::Active
            } else {
                EntityStatus::Archived
            },
        },
        version,
    ));
}
