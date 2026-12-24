// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store server's half of the store-LAN CA
//! ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 2).
//!
//! - **Its own key.** [`StoreLanKey`] is a P-256 key this machine makes once and keeps in the vault
//!   under [`SecretName::StoreLanKey`], sealed like the device credential (ADR-0151, ADR-0174). Only
//!   its public key ever leaves the machine.
//! - **Its intermediate.** POS Cloud returns one for that public key at activation, or over `/sync`
//!   ([`renew`]). It is public, so it is kept as a file beside the database ([`CHAIN_FILE`]), with
//!   the root devices trust and the public key it was issued for: a machine whose key changed
//!   (a wiped vault) sees the mismatch and asks again rather than serve leaves nobody can check.
//! - **Its leaf.** [`leaf`] mints a 90-day certificate for this machine's current LAN addresses and
//!   `<host>.local`, offline, and says when to mint again: when an address changes, or 30 days remain.
//!
//! Nothing here stands between the store and selling: without a key, an intermediate or a leaf the
//! store server serves HTTP exactly as before.

use std::path::{Path, PathBuf};

use pos_ports::cloud_sync::{ActivationGrant, CloudSync};
use pos_ports::key_vault::{KeyVault, SecretName};
use pos_ports::{PortError, Secret};
use pos_proto::store_lan::{RENEW_DAYS_BEFORE_EXPIRY, StoreLanGrant};
use rcgen::{KeyPair, PKCS_ECDSA_P256_SHA256};
use serde::{Deserialize, Serialize};

pub mod demo;
pub mod devices;
pub mod http_side;
pub mod leaf;
pub mod renew;
pub mod serve;

/// The file beside the database that holds the store server's intermediate, the root and the
/// public key they were issued for. Public data only.
pub const CHAIN_FILE: &str = "store-lan.json";

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Why the store server has no usable store-LAN key. Carries no key material.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreLanError {
    /// The vault could not be read or written.
    #[error("the vault could not keep the store-LAN key: {0}")]
    Vault(#[from] PortError),
    /// The key in the vault is not a P-256 key, or a key could not be made.
    #[error("the store-LAN key is not usable")]
    Key,
    /// A certificate could not be read or built.
    #[error("the store-LAN certificate could not be built: {0}")]
    Certificate(&'static str),
}

/// The store server's own store-LAN key. Never printed.
pub struct StoreLanKey(KeyPair);

impl core::fmt::Debug for StoreLanKey {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("StoreLanKey").finish_non_exhaustive()
    }
}

impl StoreLanKey {
    /// The key the vault holds, made and stored first if it holds none.
    ///
    /// # Errors
    ///
    /// [`StoreLanError::Vault`] when the vault cannot be read or written, [`StoreLanError::Key`]
    /// when what it holds is not a P-256 key or none can be made.
    pub async fn load_or_create<V: KeyVault>(vault: &V) -> Result<Self, StoreLanError> {
        if let Some(stored) = vault.load(SecretName::StoreLanKey).await? {
            return KeyPair::try_from(stored.expose())
                .ok()
                .filter(|key| key.algorithm() == &PKCS_ECDSA_P256_SHA256)
                .map(Self)
                .ok_or(StoreLanError::Key);
        }
        let key =
            KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|_error| StoreLanError::Key)?;
        vault
            .store(SecretName::StoreLanKey, &Secret::new(key.serialize_der()))
            .await?;
        tracing::info!("made this store server's store-LAN key (ADR-0281)");
        Ok(Self(key))
    }

    /// A key made now and kept nowhere: the demonstration store's, which has no vault.
    ///
    /// # Errors
    ///
    /// [`StoreLanError::Key`] when no key can be made.
    pub fn ephemeral() -> Result<Self, StoreLanError> {
        KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
            .map(Self)
            .map_err(|_error| StoreLanError::Key)
    }

    /// The public key as POS Cloud takes it: the uncompressed P-256 point, base64.
    #[must_use]
    pub fn public_key_base64(&self) -> String {
        base64(self.0.public_key_raw())
    }

    pub(crate) const fn key_pair(&self) -> &KeyPair {
        &self.0
    }
}

/// What [`CHAIN_FILE`] holds: the grant, and the public key it was issued for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredChain {
    /// The public key, base64, the intermediate certifies.
    pub public_key: String,
    /// What POS Cloud returned.
    pub grant: StoreLanGrant,
}

/// Where the chain file is for a store whose state directory is `state_dir`.
#[must_use]
pub fn chain_path(state_dir: &Path) -> PathBuf {
    state_dir.join(CHAIN_FILE)
}

/// The chain the file holds for `key`, or `None` when there is none, it does not parse, or it was
/// issued for another key.
#[must_use]
pub fn load_chain(path: &Path, key: &StoreLanKey) -> Option<StoredChain> {
    let text = std::fs::read(path).ok()?;
    let chain: StoredChain = serde_json::from_slice(&text).ok()?;
    if chain.public_key == key.public_key_base64() {
        Some(chain)
    } else {
        tracing::warn!(
            "the store-LAN intermediate on disk was issued for another key; asking for a new one"
        );
        None
    }
}

/// Writes the chain for `key`: to a temporary file, then renamed over the old one, so a power cut
/// leaves the old chain or the new one and never half of either.
///
/// # Errors
///
/// The I/O error when the file cannot be written.
pub fn save_chain(path: &Path, key: &StoreLanKey, grant: &StoreLanGrant) -> std::io::Result<()> {
    let chain = StoredChain {
        public_key: key.public_key_base64(),
        grant: grant.clone(),
    };
    let text = serde_json::to_vec_pretty(&chain).map_err(std::io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// Exchanges an activation code, sending the store server's store-LAN public key with it, and
/// answers the grant and, when the cloud issued one, the key and its intermediate. A vault that
/// cannot keep the key costs nothing but HTTPS: the code is exchanged without it.
///
/// # Errors
///
/// The cloud's refusal of the code, exactly as [`CloudSync::activate`] gives it.
pub async fn exchange<C: CloudSync, V: KeyVault>(
    cloud: &C,
    vault: &V,
    code: &str,
) -> Result<(ActivationGrant, Option<(StoreLanKey, StoreLanGrant)>), PortError> {
    let key = match StoreLanKey::load_or_create(vault).await {
        Ok(key) => key,
        Err(error) => {
            tracing::warn!(%error, "activating without a store-LAN key; the store will serve HTTP");
            return Ok((cloud.activate(code).await?, None));
        }
    };
    let (grant, store_lan) = cloud
        .activate_with_store_lan(code, &key.public_key_base64())
        .await?;
    Ok((grant, store_lan.map(|store_lan| (key, store_lan))))
}

/// Keeps what [`exchange`] returned in `state_dir`'s chain file. A write that fails is logged, and
/// the renewal asks again.
pub fn keep(state_dir: &Path, (key, grant): &(StoreLanKey, StoreLanGrant)) {
    if let Err(error) = save_chain(&chain_path(state_dir), key, grant) {
        tracing::warn!(%error, "the store-LAN intermediate could not be written; asking again later");
    }
}

/// Whether to ask POS Cloud for an intermediate: when there is none, or 60 days or fewer remain.
#[must_use]
pub fn needs_renewal(chain: Option<&StoredChain>, now_ms: i64) -> bool {
    chain.is_none_or(|chain| {
        chain.grant.intermediate_expiry_time.saturating_sub(now_ms)
            <= RENEW_DAYS_BEFORE_EXPIRY.saturating_mul(DAY_MS)
    })
}

/// Standard base64 with padding: the 65 bytes of a public key, nothing secret.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let symbol = |index: u32| {
        ALPHABET
            .get(usize::try_from(index & 63).unwrap_or(0))
            .map_or('A', |byte| char::from(*byte))
    };
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let [a, b, c] = [0, 1, 2].map(|at| u32::from(chunk.get(at).copied().unwrap_or(0)));
        let triple = (a << 16) | (b << 8) | c;
        out.push(symbol(triple >> 18));
        out.push(symbol(triple >> 12));
        out.push(if chunk.len() > 1 {
            symbol(triple >> 6)
        } else {
            '='
        });
        out.push(if chunk.len() > 2 { symbol(triple) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests;
