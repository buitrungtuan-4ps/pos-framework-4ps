// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN certificate authority over PostgreSQL
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md),
//! migration 0112). The root's private key is stored only wrapped by the environment key; the
//! adapter stores and returns the wrapped bytes and never sees a key.

use deadpool_postgres::Pool;

use pos_ports::{PortError, PortName};

use crate::store::{pool_unavailable, unavailable};

/// One version of the deployment's store-LAN root, as stored.
#[derive(Clone, PartialEq, Eq)]
pub struct StoreLanRootRow {
    /// The root's version, from 1.
    pub root_version: u32,
    /// The root certificate, DER.
    pub cert_der: Vec<u8>,
    /// The environment-key version that wrapped its private key.
    pub keeper_version: u32,
    /// The wrapped private key.
    pub wrapped_key: Vec<u8>,
    /// The organisation its name carries.
    pub organisation: String,
    /// When it was made, Unix milliseconds.
    pub created_at_ms: i64,
    /// When it stops being valid, Unix milliseconds.
    pub not_after_ms: i64,
}

impl core::fmt::Debug for StoreLanRootRow {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StoreLanRootRow")
            .field("root_version", &self.root_version)
            .field("keeper_version", &self.keeper_version)
            .field("created_at_ms", &self.created_at_ms)
            .finish_non_exhaustive()
    }
}

/// The newest intermediate issued to one store's server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreLanIntermediateRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// The root version that signed it.
    pub root_version: u32,
    /// The intermediate certificate, DER. Public.
    pub cert_der: Vec<u8>,
    /// When it was issued, Unix milliseconds.
    pub issued_at_ms: i64,
    /// When it stops being valid, Unix milliseconds.
    pub not_after_ms: i64,
}

/// The store-LAN CA's rows over a shared pool. Built by
/// [`PostgresStore::store_lan_ca`](crate::PostgresStore::store_lan_ca).
#[derive(Clone, Debug)]
pub struct PostgresStoreLanCa {
    pool: Pool,
}

fn version(value: i32) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

fn too_large(_error: core::num::TryFromIntError) -> PortError {
    PortError::invalid_argument(PortName::KeyKeeper, "a version is too large")
}

impl PostgresStoreLanCa {
    /// The newest root, or `None` before the deployment has made one.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn newest_root(&self) -> Result<Option<StoreLanRootRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT root_version, cert_der, keeper_version, wrapped_key, organisation, \
                 created_at_ms, not_after_ms FROM store_lan_roots \
                 ORDER BY root_version DESC LIMIT 1",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| StoreLanRootRow {
            root_version: version(row.get(0)),
            cert_der: row.get(1),
            keeper_version: version(row.get(2)),
            wrapped_key: row.get(3),
            organisation: row.get(4),
            created_at_ms: row.get(5),
            not_after_ms: row.get(6),
        }))
    }

    /// Stores a root version; `false` when that version exists, which another instance made first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn insert_root(&self, root: &StoreLanRootRow) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let root_version = i32::try_from(root.root_version).map_err(too_large)?;
        let keeper_version = i32::try_from(root.keeper_version).map_err(too_large)?;
        let inserted = connection
            .execute(
                "INSERT INTO store_lan_roots (root_version, cert_der, keeper_version, \
                 wrapped_key, organisation, created_at_ms, not_after_ms) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
                &[
                    &root_version,
                    &root.cert_der,
                    &keeper_version,
                    &root.wrapped_key,
                    &root.organisation,
                    &root.created_at_ms,
                    &root.not_after_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(inserted == 1)
    }

    /// Records the intermediate just issued to a store, replacing the one it had.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn record_intermediate(
        &self,
        intermediate: &StoreLanIntermediateRow,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let root_version = i32::try_from(intermediate.root_version).map_err(too_large)?;
        connection
            .execute(
                "INSERT INTO store_lan_intermediates (tenant_id, store_id, root_version, \
                 cert_der, issued_at_ms, not_after_ms) VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT (tenant_id, store_id) DO UPDATE SET root_version = $3, \
                 cert_der = $4, issued_at_ms = $5, not_after_ms = $6",
                &[
                    &intermediate.tenant_id,
                    &intermediate.store_id,
                    &root_version,
                    &intermediate.cert_der,
                    &intermediate.issued_at_ms,
                    &intermediate.not_after_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// The newest intermediate of each of the tenant's stores that has one.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn intermediates(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<StoreLanIntermediateRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, root_version, cert_der, issued_at_ms, not_after_ms \
                 FROM store_lan_intermediates WHERE tenant_id = $1 ORDER BY store_id",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoreLanIntermediateRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                root_version: version(row.get(2)),
                cert_der: row.get(3),
                issued_at_ms: row.get(4),
                not_after_ms: row.get(5),
            })
            .collect())
    }
}

impl crate::PostgresStore {
    /// The store-LAN CA over this pool (ADR-0281, migration 0112). Here rather than in `store.rs`,
    /// which is at its size baseline.
    #[must_use]
    pub fn store_lan_ca(&self) -> PostgresStoreLanCa {
        PostgresStoreLanCa {
            pool: self.pool.clone(),
        }
    }
}
