//! The deployment's store-LAN certificate authority
//! ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decisions 1, 2 and 8).
//!
//! POS Cloud makes one **root** per deployment (ECDSA P-256, 10 years): the deployer's own trust
//! anchor, which devices trust once at pairing. It signs nothing but **store intermediates**: one per
//! store server, valid for a year, for a public key the store server made and kept (its private key
//! never leaves the store). Each intermediate may sign only leaves (path length 0) and only for
//! private addresses and `.local` names (name constraints), so a stolen store key cannot mint a
//! certificate any browser would accept for a public site. The store server mints its own leaf for
//! its current LAN addresses, offline.
//!
//! This module builds certificates; times are Unix seconds and the caller reads the clock.
//! [`authority`] keeps the root (sealed under the environment key) and records what it issues.

use core::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, GeneralSubtree,
    IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, PKCS_ECDSA_P256_SHA256, PublicKeyData,
    SignatureAlgorithm,
};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

/// How long the root is valid: ten years.
pub const ROOT_VALIDITY_SECS: i64 = 10 * 365 * 24 * 60 * 60;
/// How long a store intermediate is valid: one year. It is renewed when 60 days remain.
pub const INTERMEDIATE_VALIDITY_SECS: i64 = 365 * 24 * 60 * 60;
/// How far back a certificate's start is set, so a device whose clock runs a little slow accepts it.
const CLOCK_SKEW_SECS: i64 = 60 * 60;

/// The private ranges and the `.local` suffix a store intermediate may sign for.
fn store_name_constraints() -> NameConstraints {
    NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)),
                8,
            )),
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)),
                12,
            )),
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)),
                16,
            )),
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)),
                7,
            )),
            GeneralSubtree::DnsName("local".to_owned()),
        ],
        excluded_subtrees: Vec::new(),
    }
}

/// Why a certificate could not be made. Carries no key material.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CaError {
    /// A time was outside what a certificate can carry.
    #[error("a validity time is out of range")]
    Time,
    /// The store server's public key is not an uncompressed P-256 point.
    #[error("the store server's public key is not one the store LAN uses")]
    PublicKey,
    /// The root's key could not be read back.
    #[error("the store-LAN root key is not usable")]
    RootKey,
    /// Building or signing the certificate failed.
    #[error("the certificate could not be built")]
    Build,
}

/// The deployment's root: its certificate and its private key (PKCS#8). The key is wiped on drop and
/// never printed by `Debug`.
pub struct StoreLanRoot {
    /// The root certificate, DER. This is what a device trusts.
    pub cert_der: Vec<u8>,
    /// The root's private key, PKCS#8 DER.
    pub key_pkcs8_der: Zeroizing<Vec<u8>>,
    /// The organisation the root was made for, which its name carries.
    pub organisation: String,
}

impl core::fmt::Debug for StoreLanRoot {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("StoreLanRoot")
            .field("fingerprint", &fingerprint(&self.cert_der))
            .field("organisation", &self.organisation)
            .finish_non_exhaustive()
    }
}

fn at(unix_secs: i64) -> Result<time::OffsetDateTime, CaError> {
    time::OffsetDateTime::from_unix_timestamp(unix_secs).map_err(|_error| CaError::Time)
}

fn root_params(organisation: &str, now_secs: i64) -> Result<CertificateParams, CaError> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "POS store LAN root");
    name.push(DnType::OrganizationName, organisation);
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.not_before = at(now_secs.saturating_sub(CLOCK_SKEW_SECS))?;
    params.not_after = at(now_secs.saturating_add(ROOT_VALIDITY_SECS))?;
    Ok(params)
}

/// A new root for the deployment `organisation` (its name as the deployer gives it).
///
/// # Errors
///
/// [`CaError::Time`] for a clock out of range, [`CaError::Build`] if the key or certificate cannot
/// be made.
pub fn new_root(organisation: &str, now_secs: i64) -> Result<StoreLanRoot, CaError> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|_error| CaError::Build)?;
    let certificate = root_params(organisation, now_secs)?
        .self_signed(&key)
        .map_err(|_error| CaError::Build)?;
    Ok(StoreLanRoot {
        cert_der: certificate.der().to_vec(),
        key_pkcs8_der: Zeroizing::new(key.serialize_der()),
        organisation: organisation.to_owned(),
    })
}

/// A store server's public key as it sends it: the uncompressed P-256 point (65 bytes, `04 ‖ x ‖
/// y`), the form `ring` and `rcgen` give as the raw public key. Taking the raw point rather than a
/// `SubjectPublicKeyInfo` keeps an ASN.1 parser out of the cloud.
struct StorePublicKey<'a>(&'a [u8]);

impl PublicKeyData for StorePublicKey<'_> {
    fn der_bytes(&self) -> &[u8] {
        self.0
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

fn intermediate_params(store_id: &str, now_secs: i64) -> Result<CertificateParams, CaError> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(
        DnType::CommonName,
        pos_proto::store_lan::intermediate_common_name(store_id),
    );
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params.name_constraints = Some(store_name_constraints());
    params.not_before = at(now_secs.saturating_sub(CLOCK_SKEW_SECS))?;
    params.not_after = at(now_secs.saturating_add(INTERMEDIATE_VALIDITY_SECS))?;
    Ok(params)
}

/// The intermediate for store server `store_id`, for the public key it sent (the raw uncompressed
/// P-256 point), signed by `root`.
///
/// # Errors
///
/// [`CaError::PublicKey`] for a key that is not an uncompressed P-256 point, [`CaError::RootKey`] when the
/// root's key cannot be read, [`CaError::Time`] and [`CaError::Build`] as [`new_root`].
pub fn issue_store_intermediate(
    root: &StoreLanRoot,
    store_id: &str,
    store_public_key: &[u8],
    now_secs: i64,
) -> Result<Vec<u8>, CaError> {
    if store_public_key.len() != 65 || store_public_key.first() != Some(&4) {
        return Err(CaError::PublicKey);
    }
    let public_key = StorePublicKey(store_public_key);
    let root_key =
        KeyPair::try_from(root.key_pkcs8_der.as_slice()).map_err(|_error| CaError::RootKey)?;
    // The issuer is rebuilt from the root's own parameters: its name and key identifier come from
    // the same organisation and key, so the intermediate chains to the certificate devices trust.
    let issuer = Issuer::new(root_params(&root.organisation, now_secs)?, root_key);
    let certificate = intermediate_params(store_id, now_secs)?
        .signed_by(&public_key, &issuer)
        .map_err(|_error| CaError::Build)?;
    Ok(certificate.der().to_vec())
}

/// A certificate's SHA-256 fingerprint as the pairing screen and the console show it: eight groups
/// of four hexadecimal digits, the first 16 bytes. A person compares it by eye.
#[must_use]
pub fn fingerprint(cert_der: &[u8]) -> String {
    let digest = Sha256::digest(cert_der);
    let mut out = String::with_capacity(39);
    for (index, pair) in digest.chunks(2).take(8).enumerate() {
        if index > 0 {
            out.push(' ');
        }
        for byte in pair {
            let _ = write!(out, "{byte:02X}");
        }
    }
    out
}

pub mod authority;

#[cfg(test)]
mod tests;
