// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory API key store, and issuing a key or a device credential into it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::auth::apikey::{
    ApiKeyAdminStore, ApiKeyId, ApiKeyStore, ApiKeyStoreError, ApiKeySummary, Scope, StoredApiKey,
    issue,
};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

use crate::FAKE_SECRET;

/// The API-key store the bearer check consults, keyed by the public id. Device credentials live in
/// a table of their own, as in the real store (ADR-0143).
#[derive(Clone, Default)]
pub(crate) struct FakeKeys {
    rows: Arc<Mutex<HashMap<ApiKeyId, StoredApiKey>>>,
    devices: Arc<Mutex<HashMap<ApiKeyId, StoredApiKey>>>,
}

impl FakeKeys {
    fn insert(&self, key: StoredApiKey) {
        self.rows.lock().expect("lock").insert(key.id, key);
    }
}

impl ApiKeyStore for FakeKeys {
    async fn lookup(&self, id: ApiKeyId) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
        Ok(self.rows.lock().expect("lock").get(&id).cloned())
    }

    async fn lookup_device(&self, id: ApiKeyId) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
        Ok(self.devices.lock().expect("lock").get(&id).cloned())
    }
}

/// Mints a box's device credential for `store` the way activation does, and returns the
/// `posdev_…` token the box would present (ADR-0143).
pub(crate) fn issue_device_credential(
    keys: &FakeKeys,
    tenant_id: TenantId,
    store: StoreId,
) -> String {
    let id = Ulid::from_u128(0x00DE_71CE);
    let (minted, token) = pos_cloud::activation::mint_device_credential(id, FAKE_SECRET);
    let stored = StoredApiKey::for_device(
        ApiKeyId::new(minted.id),
        &tenant_id.to_string(),
        &store.to_string(),
        &minted.secret_hash(),
    )
    .expect("a well-formed device row");
    keys.devices.lock().expect("lock").insert(stored.id, stored);
    token
}

impl ApiKeyAdminStore for FakeKeys {
    async fn insert(&self, key: &StoredApiKey) -> Result<(), ApiKeyStoreError> {
        self.rows.lock().expect("lock").insert(key.id, key.clone());
        Ok(())
    }

    async fn list_for_tenant(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<ApiKeySummary>, ApiKeyStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .values()
            .filter(|key| key.tenant_id == tenant_id)
            .map(|key| ApiKeySummary {
                id: key.id.to_string(),
                store_id: key.store_id.map(|id| id.to_string()),
                scopes: key.scope_wire_names(),
                revoked: key.revoked,
                expires_at_ms: key.expires_at_ms(),
                label: key.label.clone(),
                allowed_networks: key.allowed_network_strings(),
            })
            .collect())
    }

    async fn revoke(&self, id: ApiKeyId) -> Result<bool, ApiKeyStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        match rows.get_mut(&id) {
            Some(key) if !key.revoked => {
                key.revoked = true;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn cut_expiry(&self, id: ApiKeyId, until: Timestamp) -> Result<bool, ApiKeyStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        match rows.get_mut(&id) {
            Some(key) if !key.revoked => {
                key.expires_at = Some(key.expires_at.map_or(until, |at| at.min(until)));
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

/// Issues a key for `tenant_id` with `scopes` into `keys`, and returns the one-time token to present.
///
/// Each call mints a distinct id, so a test issuing more than one key does not have the second
/// silently overwrite the first in the fake's map.
pub(crate) fn issue_key(keys: &FakeKeys, tenant_id: TenantId, scopes: &[Scope]) -> String {
    issue_key_for(keys, tenant_id, None, scopes)
}

/// As [`issue_key`], but bound to one store — a *store's* own credential (S1).
///
/// The `/sync/stores/{store_id}/…` routes require this: a key that names no store, or names another
/// one, is refused there however good its scopes.
pub(crate) fn issue_store_key(
    keys: &FakeKeys,
    tenant_id: TenantId,
    store: StoreId,
    scopes: &[Scope],
) -> String {
    issue_key_for(keys, tenant_id, Some(store), scopes)
}

pub(crate) fn issue_key_for(
    keys: &FakeKeys,
    tenant_id: TenantId,
    store: Option<StoreId>,
    scopes: &[Scope],
) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0x00A1_1CE0);
    let id = ApiKeyId::new(Ulid::from_u128(u128::from(
        NEXT_ID.fetch_add(1, Ordering::Relaxed),
    )));
    let (stored, token) = issue(
        id,
        tenant_id,
        store,
        scopes.iter().copied().collect(),
        FAKE_SECRET,
        None,
    );
    keys.insert(stored);
    token
}
