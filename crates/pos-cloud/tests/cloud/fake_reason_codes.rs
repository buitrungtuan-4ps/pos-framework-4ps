// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory reason-code store (ADR-0115).

use std::sync::{Arc, Mutex};

use pos_cloud::reason_codes::{ReasonCodeStore, ReasonCodeStoreError};
use pos_cloud::version::{CreateOutcome, UpdateOutcome, Version, Versioned};
use pos_proto::ids::{ReasonCodeId, TenantId};
use pos_proto::reason_codes::PublishedReasonCode;

use crate::NOW_MS;

/// An in-memory `ReasonCodeStore` for the route tests.
///
/// Tenant-scoped and version-carrying like the real thing, because that is what the routes under
/// test depend on: a create refuses a taken id, an update applies only at the version a read handed
/// back, and the list is where the console obtains it.
/// One stored entry: which tenant authored it, and the record with the version it stands at.
pub(crate) type ReasonCodeRow = (TenantId, Versioned<PublishedReasonCode>);

#[derive(Default, Clone)]
pub(crate) struct FakeReasonCodes {
    pub(crate) rows: Arc<Mutex<Vec<ReasonCodeRow>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeReasonCodes {
    /// The fake's stand-in for `xmin` (ADR-0094): a token that changes on every successful write.
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }
}

impl ReasonCodeStore for FakeReasonCodes {
    async fn list(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<PublishedReasonCode>>, ReasonCodeStoreError> {
        let rows = self.rows.lock().expect("lock");
        let mut mine: Vec<Versioned<PublishedReasonCode>> = rows
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, row)| row.clone())
            .collect();
        mine.sort_by_key(|row| row.record.id.as_ulid().to_u128());
        Ok(mine)
    }

    async fn get(
        &self,
        tenant_id: TenantId,
        reason_code_id: ReasonCodeId,
    ) -> Result<Option<Versioned<PublishedReasonCode>>, ReasonCodeStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|(owner, row)| *owner == tenant_id && row.record.id == reason_code_id)
            .map(|(_, row)| row.clone()))
    }

    async fn create(
        &self,
        tenant_id: TenantId,
        reason_code: &PublishedReasonCode,
    ) -> Result<CreateOutcome, ReasonCodeStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        if rows
            .iter()
            .any(|(owner, row)| *owner == tenant_id && row.record.id == reason_code.id)
        {
            return Ok(CreateOutcome::AlreadyExists);
        }
        rows.push((
            tenant_id,
            Versioned::edited(reason_code.clone(), version.clone(), NOW_MS),
        ));
        Ok(CreateOutcome::Created(version))
    }

    async fn update(
        &self,
        tenant_id: TenantId,
        reason_code: &PublishedReasonCode,
        expected: &Version,
    ) -> Result<UpdateOutcome, ReasonCodeStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        let Some((_, row)) = rows
            .iter_mut()
            .find(|(owner, row)| *owner == tenant_id && row.record.id == reason_code.id)
        else {
            return Ok(UpdateOutcome::NotFound);
        };
        if &row.etag != expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.record = reason_code.clone();
        row.etag = version.clone();
        // The real adapter's `updated_at` moves on every write; a fake that stamped only on create
        // would let a read-path bug that pins the create instant pass.
        row.updated_at_ms = Some(NOW_MS);
        Ok(UpdateOutcome::Updated(version))
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        reason_code_id: ReasonCodeId,
    ) -> Result<(), ReasonCodeStoreError> {
        self.rows
            .lock()
            .expect("lock")
            .retain(|(owner, row)| !(*owner == tenant_id && row.record.id == reason_code_id));
        Ok(())
    }
}
