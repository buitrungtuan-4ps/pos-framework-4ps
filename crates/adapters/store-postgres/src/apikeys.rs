// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The API-key table over PostgreSQL (P7, [ADR-0037](../../../../docs/adr/0037-api-keys.md)).
//!
//! A key is looked up by its public `id` — the ULID half of the `pos_<id>_<secret>` token — which is
//! the primary key, so the lookup is a single-row fetch. This adapter keeps only the SQL and returns
//! the row's columns as an [`ApiKeyRow`] of plain types; `pos-cloud` implements its `ApiKeyStore`
//! seam over this type, rebuilding its `StoredApiKey` from the row and then verifying the presented
//! secret against `secret_hash` in constant time. Only the hash is stored, never the secret.
//!
//! A box's device credential (`posdev_<id>_<secret>`, minted by activation into
//! `device_credentials`) is fetched here too, joined to the device registry so that archiving the
//! device ends it ([ADR-0143](../../../../docs/adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)).

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// One API-key row, as plain types — no cloud-domain type crosses the adapter boundary.
///
/// `pos-cloud` converts this into its `StoredApiKey`: `tenant_id` parses to a `TenantId`,
/// `secret_hash` is the 32-byte SHA-256, `scopes` are the wire names (unknown ones dropped,
/// deny-by-default), and `expires_at_ms` is milliseconds since the Unix epoch.
#[derive(Clone, Debug)]
pub struct ApiKeyRow {
    /// The tenant the key acts for.
    pub tenant_id: String,
    /// The one store the key acts for, or `None` for a tenant-wide key.
    pub store_id: Option<String>,
    /// `SHA-256(secret)` — 32 bytes.
    pub secret_hash: Vec<u8>,
    /// The granted scopes, as their wire names.
    pub scopes: Vec<String>,
    /// Whether the key has been revoked.
    pub revoked: bool,
    /// When the key expires, in milliseconds since the Unix epoch, if ever.
    pub expires_at_ms: Option<i64>,
    /// The partner the key is for, or `None` (ADR-0287).
    pub label: Option<String>,
    /// The networks the key may be used from, as `address/prefix`; empty means any.
    pub allowed_networks: Vec<String>,
}

/// A freshly issued key to insert, as plain types. Only the hash of the secret, never the secret.
#[derive(Clone, Debug)]
pub struct NewApiKeyRow<'row> {
    /// The public id (a ULID string).
    pub id: &'row str,
    /// The tenant the key acts for.
    pub tenant_id: &'row str,
    /// The one store the key acts for, or `None` for a tenant-wide key.
    pub store_id: Option<&'row str>,
    /// `SHA-256(secret)` — 32 bytes.
    pub secret_hash: &'row [u8],
    /// The granted scopes, as their wire names.
    pub scopes: &'row [String],
    /// When the key expires, in milliseconds since the Unix epoch, if ever.
    pub expires_at_ms: Option<i64>,
    /// The partner the key is for, or `None` (ADR-0287).
    pub label: Option<&'row str>,
    /// The networks the key may be used from; empty means any.
    pub allowed_networks: &'row [String],
}

/// One device-credential row, as plain types, with whether its device is archived.
///
/// `pos-cloud` converts a live one into a store-bound key carrying the box's scopes, and treats an
/// archived one as absent (ADR-0143).
#[derive(Clone, Debug)]
pub struct DeviceCredentialRow {
    /// The tenant the box belongs to.
    pub tenant_id: String,
    /// The store the box was activated for.
    pub store_id: String,
    /// `SHA-256(secret)` — 32 bytes.
    pub secret_hash: Vec<u8>,
    /// Whether the credential's device is archived in the registry. A credential whose device has
    /// no registry row is not archived: activation does not require one.
    pub archived: bool,
}

/// One row of a key listing — metadata only, never the secret hash.
///
/// `pos-cloud` converts this into its `ApiKeySummary` for the `/admin/api-keys` list response.
#[derive(Clone, Debug)]
pub struct ApiKeySummaryRow {
    /// The public id (the ULID half of the token).
    pub id: String,
    /// The one store the key acts for, or `None` for a tenant-wide key.
    pub store_id: Option<String>,
    /// The granted scopes, as their wire names.
    pub scopes: Vec<String>,
    /// Whether the key has been revoked.
    pub revoked: bool,
    /// When the key expires, in milliseconds since the Unix epoch, if ever.
    pub expires_at_ms: Option<i64>,
    /// The partner the key is for, or `None` (ADR-0287).
    pub label: Option<String>,
    /// The networks the key may be used from, as `address/prefix`; empty means any.
    pub allowed_networks: Vec<String>,
}

/// The API-key store over a shared pool. Built by [`PostgresStore::api_keys`](crate::PostgresStore::api_keys).
#[derive(Clone, Debug)]
pub struct PostgresApiKeys {
    pool: Pool,
}

impl PostgresApiKeys {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Fetches the key with the public `id` (a ULID string), or `None` if there is no such key.
    ///
    /// A miss is `Ok(None)`, not an error: an unknown key is refused exactly as a bad secret is, so
    /// the two cannot be told apart. An `Err` means the database itself was unreachable.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch(&self, id: &str) -> Result<Option<ApiKeyRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT tenant_id, store_id, secret_hash, scopes, revoked, expires_at, label, \
                        allowed_networks \
                 FROM api_keys WHERE id = $1",
                &[&id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| ApiKeyRow {
            tenant_id: row.get(0),
            store_id: row.get(1),
            secret_hash: row.get(2),
            scopes: row.get(3),
            revoked: row.get(4),
            expires_at_ms: row.get(5),
            label: row.get(6),
            allowed_networks: row.get(7),
        }))
    }

    /// Fetches the device credential with the public `id` (a ULID string), or `None` if there is no
    /// such credential. Whether its device is archived comes back on the row, so the one read answers
    /// both questions and an archived box is refused as an unknown one is.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_device_credential(
        &self,
        id: &str,
    ) -> Result<Option<DeviceCredentialRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT dc.tenant_id, dc.store_id, dc.secret_hash, \
                        COALESCE(d.status = 'archived', false) \
                 FROM device_credentials dc \
                 LEFT JOIN devices d ON d.device_id = dc.device_id AND d.tenant_id = dc.tenant_id \
                 WHERE dc.id = $1",
                &[&id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| DeviceCredentialRow {
            tenant_id: row.get(0),
            store_id: row.get(1),
            secret_hash: row.get(2),
            archived: row.get(3),
        }))
    }

    /// Inserts a freshly issued key. Only the `secret_hash` is stored, never the secret.
    ///
    /// A duplicate `id` is a conflict (an error), not an overwrite — a CSPRNG id makes that
    /// astronomically unlikely, and silently replacing a key would be worse than failing loudly.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails (a duplicate
    /// id among them).
    pub async fn insert(&self, key: &NewApiKeyRow<'_>) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO api_keys (id, tenant_id, store_id, secret_hash, scopes, expires_at, \
                                       label, allowed_networks) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                &[
                    &key.id,
                    &key.tenant_id,
                    &key.store_id,
                    &key.secret_hash,
                    &key.scopes,
                    &key.expires_at_ms,
                    &key.label,
                    &key.allowed_networks,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Lists a tenant's keys as metadata only, newest first. The secret hash is never selected.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn list_for_tenant(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<ApiKeySummaryRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT id, store_id, scopes, revoked, expires_at, label, allowed_networks \
                 FROM api_keys WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| ApiKeySummaryRow {
                id: row.get(0),
                store_id: row.get(1),
                scopes: row.get(2),
                revoked: row.get(3),
                expires_at_ms: row.get(4),
                label: row.get(5),
                allowed_networks: row.get(6),
            })
            .collect())
    }

    /// Revokes the key with `id`, returning whether a live key was found and revoked.
    ///
    /// Idempotent: revoking an already-revoked or absent key changes no row and returns `false`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn revoke(&self, id: &str) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let changed = connection
            .execute(
                "UPDATE api_keys SET revoked = true WHERE id = $1 AND revoked = false",
                &[&id],
            )
            .await
            .map_err(unavailable)?;
        Ok(changed == 1)
    }

    /// Brings the live key's expiry forward to `until_ms`, keeping an earlier one, and never
    /// extending it (ADR-0287 decision 4). Returns whether a live key was found.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn cut_expiry(&self, id: &str, until_ms: i64) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let changed = connection
            .execute(
                "UPDATE api_keys SET expires_at = LEAST(COALESCE(expires_at, $2), $2) \
                 WHERE id = $1 AND revoked = false",
                &[&id, &until_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(changed == 1)
    }
}
