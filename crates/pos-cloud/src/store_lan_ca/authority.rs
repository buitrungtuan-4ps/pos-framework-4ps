// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The deployment's store-LAN CA at work
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decisions 1 and 2; [ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rules 1 and 2).
//!
//! [`StoreLanAuthority`] makes the root **on first need**: the first store server that sends its
//! public key, at activation, at a claim or over `/sync`. The root's private key is wrapped by the
//! environment key ([`KeyKeeper`], ADR-0217) before it is stored, so the database holds only the
//! certificate and wrapped bytes; it is unwrapped for the moment it signs an intermediate and wiped
//! when that is done. Two cloud instances that race to make it both try to store version 1, and the
//! one that loses reads the winner's back, so a deployment has one root.
//!
//! Each intermediate issued is recorded per store (the newest replaces the older), which is what
//! the console's store list shows and what a store's renewal is measured against.

use core::fmt::Write as _;
use core::future::Future;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pos_ports::Secret;
use pos_ports::key_keeper::{KeyKeeper, WrappedKey};
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::store_lan::StoreLanGrant;
use sha2::{Digest as _, Sha256};
use store_postgres::{PostgresStoreLanCa, StoreLanIntermediateRow, StoreLanRootRow};
use zeroize::Zeroizing;

use super::{
    CaError, INTERMEDIATE_VALIDITY_SECS, ROOT_VALIDITY_SECS, StoreLanRoot, fingerprint,
    issue_store_intermediate, new_root,
};

/// The root version this slice makes. Rotation (ADR-0281 decision 7) adds the next.
const FIRST_ROOT_VERSION: u32 = 1;

/// Why the CA could not do what was asked. Carries no key material.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuthorityError {
    /// Building or signing a certificate failed, or the store server's key is not one.
    #[error(transparent)]
    Ca(#[from] CaError),
    /// The store server's public key is not base64.
    #[error("the store server's public key is not base64")]
    Encoding,
    /// The environment key could not wrap or unwrap the root's key.
    #[error("the environment key could not seal or open the store-LAN root: {0}")]
    Keeper(String),
    /// The database could not be read or written.
    #[error("the store-LAN CA store failed: {0}")]
    Store(String),
}

/// Where the CA keeps its rows: `store-postgres` migration 0112, or memory for tests.
pub trait StoreLanCaStore: Send + Sync {
    /// The newest root, if the deployment has made one.
    fn newest_root(
        &self,
    ) -> impl Future<Output = Result<Option<StoreLanRootRow>, AuthorityError>> + Send;
    /// Stores a root version; `false` when another instance stored that version first.
    fn insert_root(
        &self,
        root: &StoreLanRootRow,
    ) -> impl Future<Output = Result<bool, AuthorityError>> + Send;
    /// Records the intermediate just issued to a store, replacing its older one.
    fn record_intermediate(
        &self,
        intermediate: &StoreLanIntermediateRow,
    ) -> impl Future<Output = Result<(), AuthorityError>> + Send;
    /// The newest intermediate of each of the tenant's stores that has one.
    fn intermediates(
        &self,
        tenant_id: &str,
    ) -> impl Future<Output = Result<Vec<StoreLanIntermediateRow>, AuthorityError>> + Send;
}

fn store_error(error: impl core::fmt::Display) -> AuthorityError {
    AuthorityError::Store(error.to_string())
}

impl StoreLanCaStore for PostgresStoreLanCa {
    async fn newest_root(&self) -> Result<Option<StoreLanRootRow>, AuthorityError> {
        Self::newest_root(self).await.map_err(store_error)
    }

    async fn insert_root(&self, root: &StoreLanRootRow) -> Result<bool, AuthorityError> {
        Self::insert_root(self, root).await.map_err(store_error)
    }

    async fn record_intermediate(
        &self,
        intermediate: &StoreLanIntermediateRow,
    ) -> Result<(), AuthorityError> {
        Self::record_intermediate(self, intermediate)
            .await
            .map_err(store_error)
    }

    async fn intermediates(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<StoreLanIntermediateRow>, AuthorityError> {
        Self::intermediates(self, tenant_id)
            .await
            .map_err(store_error)
    }
}

/// The most stores [`MemoryStoreLanCa`] records: it is for tests and a demonstration cloud.
const MEMORY_STORES_MAX: usize = 10_000;

/// The CA's rows in memory, for tests and a demonstration cloud without a database.
#[derive(Clone, Debug, Default)]
pub struct MemoryStoreLanCa {
    inner: Arc<Mutex<MemoryRows>>,
}

#[derive(Debug, Default)]
struct MemoryRows {
    roots: BTreeMap<u32, StoreLanRootRow>,
    intermediates: BTreeMap<(String, String), StoreLanIntermediateRow>,
}

impl MemoryStoreLanCa {
    fn with<T>(&self, read: impl FnOnce(&mut MemoryRows) -> T) -> T {
        read(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl StoreLanCaStore for MemoryStoreLanCa {
    async fn newest_root(&self) -> Result<Option<StoreLanRootRow>, AuthorityError> {
        Ok(self.with(|rows| rows.roots.values().next_back().cloned()))
    }

    async fn insert_root(&self, root: &StoreLanRootRow) -> Result<bool, AuthorityError> {
        Ok(self.with(|rows| {
            if rows.roots.contains_key(&root.root_version) {
                return false;
            }
            rows.roots.insert(root.root_version, root.clone());
            true
        }))
    }

    async fn record_intermediate(
        &self,
        intermediate: &StoreLanIntermediateRow,
    ) -> Result<(), AuthorityError> {
        self.with(|rows| {
            let key = (
                intermediate.tenant_id.clone(),
                intermediate.store_id.clone(),
            );
            if rows.intermediates.len() >= MEMORY_STORES_MAX
                && !rows.intermediates.contains_key(&key)
            {
                return Err(AuthorityError::Store("the memory CA store is full".into()));
            }
            rows.intermediates.insert(key, intermediate.clone());
            Ok(())
        })
    }

    async fn intermediates(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<StoreLanIntermediateRow>, AuthorityError> {
        Ok(self.with(|rows| {
            rows.intermediates
                .values()
                .filter(|row| row.tenant_id == tenant_id)
                .cloned()
                .collect()
        }))
    }
}

/// The root as the console sees it: public facts only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootFacts {
    /// The root certificate, DER.
    pub cert_der: Vec<u8>,
    /// When it was made, Unix milliseconds.
    pub created_time: i64,
    /// When it stops being valid, Unix milliseconds.
    pub not_after_time: i64,
}

/// The deployment's store-LAN CA: the root sealed under the environment key, and every store's
/// newest intermediate.
pub struct StoreLanAuthority<K, S, C> {
    keeper: K,
    store: S,
    clock: C,
    organisation: String,
}

impl<K, S, C> core::fmt::Debug for StoreLanAuthority<K, S, C> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("StoreLanAuthority")
            .field("organisation", &self.organisation)
            .finish_non_exhaustive()
    }
}

fn millis(secs: i64) -> i64 {
    secs.saturating_mul(1000)
}

impl<K, S, C> StoreLanAuthority<K, S, C>
where
    K: KeyKeeper,
    S: StoreLanCaStore,
    C: ClockSource,
{
    /// The CA over `keeper` (the environment key), `store` and `clock`; a root it makes carries
    /// `organisation` in its name.
    pub fn new(keeper: K, store: S, clock: C, organisation: impl Into<String>) -> Self {
        Self {
            keeper,
            store,
            clock,
            organisation: organisation.into(),
        }
    }

    fn now_secs(&self) -> i64 {
        self.clock
            .now()
            .as_milliseconds_since_epoch()
            .div_euclid(1000)
    }

    /// The root's public facts, or `None` before the deployment has made one. Opens nothing.
    ///
    /// # Errors
    ///
    /// [`AuthorityError::Store`] when the database cannot be read.
    pub async fn root_facts(&self) -> Result<Option<RootFacts>, AuthorityError> {
        Ok(self.store.newest_root().await?.map(|row| RootFacts {
            cert_der: row.cert_der,
            created_time: row.created_at_ms,
            not_after_time: row.not_after_ms,
        }))
    }

    /// The newest intermediate of each of the tenant's stores that has one.
    ///
    /// # Errors
    ///
    /// [`AuthorityError::Store`] when the database cannot be read.
    pub async fn intermediates(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<StoreLanIntermediateRow>, AuthorityError> {
        self.store.intermediates(&tenant_id.to_string()).await
    }

    /// The root with its private key, if the deployment has made one: for the deployer's key
    /// bundle (ADR-0280 rule 2), which never makes a root as a side effect.
    ///
    /// # Errors
    ///
    /// [`AuthorityError`] when the root cannot be read or opened.
    pub async fn root_if_made(&self) -> Result<Option<(u32, StoreLanRoot)>, AuthorityError> {
        match self.store.newest_root().await? {
            Some(row) => Ok(Some(self.open(row).await?)),
            None => Ok(None),
        }
    }

    /// The root with its private key, made and stored first if the deployment has none. For
    /// signing, and for the deployer's key bundle (ADR-0280 rule 2); the key is wiped when the
    /// value is dropped.
    ///
    /// # Errors
    ///
    /// [`AuthorityError`] when the root cannot be made, sealed, stored, read or opened.
    pub async fn root(&self) -> Result<(u32, StoreLanRoot), AuthorityError> {
        if let Some(row) = self.store.newest_root().await? {
            return self.open(row).await;
        }
        let now_secs = self.now_secs();
        let root = new_root(&self.organisation, now_secs)?;
        let wrapped = self
            .keeper
            .wrap(&Secret::new(root.key_pkcs8_der.to_vec()))
            .await
            .map_err(|error| AuthorityError::Keeper(error.to_string()))?;
        let row = StoreLanRootRow {
            root_version: FIRST_ROOT_VERSION,
            cert_der: root.cert_der.clone(),
            keeper_version: wrapped.keeper_version,
            wrapped_key: wrapped.bytes,
            organisation: root.organisation.clone(),
            created_at_ms: millis(now_secs),
            not_after_ms: millis(now_secs.saturating_add(ROOT_VALIDITY_SECS)),
        };
        if self.store.insert_root(&row).await? {
            tracing::info!(
                fingerprint = %fingerprint(&root.cert_der),
                "made the deployment's store-LAN root (ADR-0281)"
            );
            return Ok((FIRST_ROOT_VERSION, root));
        }
        // Another instance stored its root first: use that one, so the deployment has one root.
        let winner = self
            .store
            .newest_root()
            .await?
            .ok_or_else(|| AuthorityError::Store("the store-LAN root vanished".into()))?;
        self.open(winner).await
    }

    async fn open(&self, row: StoreLanRootRow) -> Result<(u32, StoreLanRoot), AuthorityError> {
        let key = self
            .keeper
            .unwrap(&WrappedKey {
                keeper_version: row.keeper_version,
                bytes: row.wrapped_key,
            })
            .await
            .map_err(|error| AuthorityError::Keeper(error.to_string()))?;
        Ok((
            row.root_version,
            StoreLanRoot {
                cert_der: row.cert_der,
                key_pkcs8_der: Zeroizing::new(key.expose().to_vec()),
                organisation: row.organisation,
            },
        ))
    }

    /// Issues `store_id`'s intermediate for `public_key` (the uncompressed P-256 point, base64),
    /// making the root first if need be, and records it.
    ///
    /// # Errors
    ///
    /// [`AuthorityError::Encoding`] or [`CaError::PublicKey`] for a key that is not one, and the
    /// errors of [`Self::root`].
    pub async fn issue(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        public_key: &str,
    ) -> Result<StoreLanGrant, AuthorityError> {
        let public_key = STANDARD
            .decode(public_key.trim())
            .map_err(|_error| AuthorityError::Encoding)?;
        let (root_version, root) = self.root().await?;
        let now_secs = self.now_secs();
        let intermediate =
            issue_store_intermediate(&root, &store_id.to_string(), &public_key, now_secs)?;
        let not_after_ms = millis(now_secs.saturating_add(INTERMEDIATE_VALIDITY_SECS));
        self.store
            .record_intermediate(&StoreLanIntermediateRow {
                tenant_id: tenant_id.to_string(),
                store_id: store_id.to_string(),
                root_version,
                cert_der: intermediate.clone(),
                issued_at_ms: millis(now_secs),
                not_after_ms,
            })
            .await?;
        Ok(StoreLanGrant {
            intermediate_pem: pem_certificate(&intermediate),
            root_pem: pem_certificate(&root.cert_der),
            root_fingerprint: fingerprint(&root.cert_der),
            intermediate_expiry_time: not_after_ms,
        })
    }
}

/// A future the type-erased CA answers with.
pub type CaFuture<'a, T> =
    core::pin::Pin<Box<dyn Future<Output = Result<T, AuthorityError>> + Send + 'a>>;

/// [`StoreLanAuthority`] without its type parameters, for the routes that share one.
pub trait StoreLanCa: Send + Sync {
    /// [`StoreLanAuthority::root_facts`].
    fn root_facts(&self) -> CaFuture<'_, Option<RootFacts>>;
    /// [`StoreLanAuthority::intermediates`].
    fn intermediates(&self, tenant_id: TenantId) -> CaFuture<'_, Vec<StoreLanIntermediateRow>>;
    /// [`StoreLanAuthority::issue`].
    fn issue(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        public_key: String,
    ) -> CaFuture<'_, StoreLanGrant>;
}

impl<K, S, C> StoreLanCa for StoreLanAuthority<K, S, C>
where
    K: KeyKeeper,
    S: StoreLanCaStore,
    C: ClockSource + Send + Sync,
{
    fn root_facts(&self) -> CaFuture<'_, Option<RootFacts>> {
        Box::pin(Self::root_facts(self))
    }

    fn intermediates(&self, tenant_id: TenantId) -> CaFuture<'_, Vec<StoreLanIntermediateRow>> {
        Box::pin(Self::intermediates(self, tenant_id))
    }

    fn issue(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        public_key: String,
    ) -> CaFuture<'_, StoreLanGrant> {
        Box::pin(async move { Self::issue(self, tenant_id, store_id, &public_key).await })
    }
}

/// The activation and claim routes' seam over a shared CA: a failed issue is logged and answers
/// `None`, so the box is activated all the same and serves HTTP.
#[derive(Clone)]
pub struct IssuerOf(pub Arc<dyn StoreLanCa>);

impl core::fmt::Debug for IssuerOf {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("IssuerOf")
    }
}

impl pos_cloud_devices::store_lan::StoreLanIssuer for IssuerOf {
    fn issue(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        public_key: String,
    ) -> pos_cloud_devices::store_lan::IssueFuture<'_> {
        Box::pin(async move {
            match self.0.issue(tenant_id, store_id, public_key).await {
                Ok(grant) => Some(grant),
                Err(error) => {
                    tracing::warn!(%error, "no store-LAN intermediate was issued; the store serves HTTP");
                    None
                }
            }
        })
    }
}

/// A certificate as PEM: its DER in base64, 64 characters a line, between the usual markers.
#[must_use]
pub fn pem_certificate(der: &[u8]) -> String {
    pem("CERTIFICATE", der)
}

/// A PKCS#8 private key as PEM, for the deployer's key bundle only. Wiped on drop.
#[must_use]
pub fn pem_private_key(pkcs8_der: &[u8]) -> Zeroizing<String> {
    Zeroizing::new(pem("PRIVATE KEY", pkcs8_der))
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = Zeroizing::new(STANDARD.encode(der));
    let mut out = String::with_capacity(body.len() + body.len() / 64 + 60);
    let _ = writeln!(out, "-----BEGIN {label}-----");
    for line in body.as_bytes().chunks(64) {
        out.push_str(core::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    let _ = writeln!(out, "-----END {label}-----");
    out
}

/// A certificate's full SHA-256 as upper-case hexadecimal pairs joined by colons: the form an
/// operating system's certificate viewer and an MDM console show.
#[must_use]
pub fn fingerprint_sha256(cert_der: &[u8]) -> String {
    let digest = Sha256::digest(cert_der);
    let mut out = String::with_capacity(95);
    for (index, byte) in digest.iter().enumerate() {
        if index > 0 {
            out.push(':');
        }
        let _ = write!(out, "{byte:02X}");
    }
    out
}

#[cfg(test)]
mod tests;
