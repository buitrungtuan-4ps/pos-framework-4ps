// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store server's leaf certificate, minted offline under its own intermediate
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 2).
//!
//! A leaf names what devices dial: this machine's private LAN addresses and `<host>.local`. Its
//! intermediate may sign for nothing else (name constraints), so an address outside the private
//! ranges, `localhost` or a bare host name is left out rather than put in a leaf every device would
//! then refuse. A leaf lasts 90 days and is minted again when the names change (a DHCP lease moved)
//! or 30 days remain, with no call to the cloud: a week offline never breaks HTTPS.
//!
//! The leaf's own key lives in memory only, and a new one is made with every leaf. Devices trust
//! the root, not the leaf, so a restart that mints afresh changes nothing for them.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::collections::BTreeSet;
use std::sync::Arc;

use pos_proto::store_lan::intermediate_common_name;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, SanType,
};
use tokio_rustls::rustls::RootCertStore;
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::client::danger::ServerCertVerifier as _;
use tokio_rustls::rustls::crypto::ring::default_provider;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use zeroize::Zeroizing;

use super::{StoreLanError, StoreLanKey, StoredChain};

/// How long a leaf is valid: 90 days.
pub const LEAF_VALIDITY_SECS: i64 = 90 * DAY_SECS;
/// How many days before its leaf expires the store server mints a new one.
pub const REMINT_DAYS_BEFORE_EXPIRY: i64 = 30;
/// How far back a leaf's start is set, for a device whose clock runs a little slow.
const CLOCK_SKEW_SECS: i64 = 60 * 60;
const DAY_SECS: i64 = 24 * 60 * 60;
/// The most names one leaf carries: a store server has a handful of interfaces, not hundreds.
const NAMES_MAX: usize = 16;

/// What a leaf names: this machine's private LAN addresses, and its `.local` host name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LanNames {
    /// The private addresses, in order.
    pub addresses: BTreeSet<IpAddr>,
    /// `<host>.local`, when the host name makes one.
    pub host: Option<String>,
}

impl LanNames {
    /// The names among `addresses` and `host_name` a store intermediate may sign for: private
    /// addresses only, and the host name as one lower-case `.local` label.
    #[must_use]
    pub fn from_candidates(
        addresses: impl IntoIterator<Item = IpAddr>,
        host_name: Option<&str>,
    ) -> Self {
        Self {
            addresses: addresses
                .into_iter()
                .filter(|address| is_lan(*address))
                .take(NAMES_MAX)
                .collect(),
            host: host_name.and_then(local_name),
        }
    }

    /// Whether there is anything to name. A leaf with no name is no leaf.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.addresses.is_empty() && self.host.is_none()
    }

    /// The names as a device would dial them, addresses first.
    #[must_use]
    pub fn dialled(&self) -> Vec<String> {
        self.addresses
            .iter()
            .map(ToString::to_string)
            .chain(self.host.clone())
            .collect()
    }
}

/// Whether `address` is in a range a store intermediate may sign for: 10/8, 172.16/12, 192.168/16
/// or `fc00::/7`.
#[must_use]
pub fn is_lan(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_private(),
        IpAddr::V6(v6) => (v6.segments().first().copied().unwrap_or(0) & 0xfe00) == 0xfc00,
    }
}

/// `host` as one DNS label under `.local`, or `None` when nothing of it is a label.
fn local_name(host: &str) -> Option<String> {
    let label: String = host
        .trim()
        .split('.')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .map(|c| c.to_ascii_lowercase())
        .take(63)
        .collect();
    let label = label.trim_matches('-');
    (!label.is_empty()).then(|| format!("{label}.local"))
}

/// This machine's names, read without a network call: `advertised` (the pairing address, when set),
/// `bind` when it is a concrete address, the address the operating system would route the LAN
/// from, and the host name.
pub async fn discover(advertised: Option<IpAddr>, bind: IpAddr) -> LanNames {
    let mut candidates: Vec<IpAddr> = advertised.into_iter().collect();
    if !bind.is_unspecified() {
        candidates.push(bind);
    }
    // Connecting a UDP socket sends nothing: it only asks the routing table which local address
    // would be used, which on a store PC is its LAN address.
    for probe in [
        IpAddr::V4(Ipv4Addr::new(10, 255, 255, 255)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 255, 255)),
        IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1)),
    ] {
        if let Some(local) = routed_from(probe).await {
            candidates.push(local);
        }
    }
    LanNames::from_candidates(candidates, host_name().as_deref())
}

async fn routed_from(probe: IpAddr) -> Option<IpAddr> {
    let any = if probe.is_ipv4() {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        IpAddr::V6(Ipv6Addr::UNSPECIFIED)
    };
    let socket = tokio::net::UdpSocket::bind((any, 0)).await.ok()?;
    socket.connect((probe, 9)).await.ok()?;
    socket.local_addr().ok().map(|local| local.ip())
}

/// The machine's host name, from the environment or `/etc/hostname`.
fn host_name() -> Option<String> {
    ["HOSTNAME", "COMPUTERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// A leaf and what it names, ready for a TLS listener: the chain (leaf, then intermediate) and
/// the leaf's private key. The key is wiped on drop and never printed.
pub struct MintedLeaf {
    /// The leaf, then the intermediate, DER.
    pub chain: Vec<CertificateDer<'static>>,
    /// The leaf's private key, PKCS#8 DER.
    pub key_pkcs8_der: Zeroizing<Vec<u8>>,
    /// What the leaf names.
    pub names: LanNames,
    /// When the leaf stops being valid, Unix seconds.
    pub not_after_secs: i64,
}

impl core::fmt::Debug for MintedLeaf {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("MintedLeaf")
            .field("names", &self.names)
            .field("not_after_secs", &self.not_after_secs)
            .finish_non_exhaustive()
    }
}

impl MintedLeaf {
    /// Whether to mint again: the names changed, or 30 days or fewer remain.
    #[must_use]
    pub fn needs_reminting(&self, names: &LanNames, now_secs: i64) -> bool {
        &self.names != names
            || self.not_after_secs.saturating_sub(now_secs)
                <= REMINT_DAYS_BEFORE_EXPIRY.saturating_mul(DAY_SECS)
    }
}

fn at(unix_secs: i64) -> Result<time::OffsetDateTime, StoreLanError> {
    time::OffsetDateTime::from_unix_timestamp(unix_secs)
        .map_err(|_error| StoreLanError::Certificate("a validity time is out of range"))
}

/// The intermediate as an issuer: its name, which the cloud gave it from the same
/// [`intermediate_common_name`], and the store server's own key, which it certifies.
fn intermediate_issuer<'a>(store_id: &str, key: &'a StoreLanKey) -> Issuer<'a, &'a KeyPair> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, intermediate_common_name(store_id));
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    Issuer::new(params, key.key_pair())
}

/// Mints a leaf for `names` under `chain`'s intermediate with `key`, valid from about now for 90
/// days, and checks it chains to the root before handing it over.
///
/// # Errors
///
/// [`StoreLanError::Certificate`] when there is nothing to name, a certificate cannot be read or
/// built, or the leaf does not chain to the root (which a listener must never serve).
pub fn mint(
    key: &StoreLanKey,
    chain: &StoredChain,
    store_id: &str,
    names: &LanNames,
    now_secs: i64,
) -> Result<MintedLeaf, StoreLanError> {
    if names.is_empty() {
        return Err(StoreLanError::Certificate(
            "this machine has no private LAN address or host name to name",
        ));
    }
    let intermediate = CertificateDer::from_pem_slice(chain.grant.intermediate_pem.as_bytes())
        .map_err(|_error| StoreLanError::Certificate("the intermediate is not PEM"))?;
    let root = CertificateDer::from_pem_slice(chain.grant.root_pem.as_bytes())
        .map_err(|_error| StoreLanError::Certificate("the root is not PEM"))?;

    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(
        DnType::CommonName,
        names.dialled().first().cloned().unwrap_or_default(),
    );
    params.distinguished_name = name;
    params.subject_alt_names = names
        .addresses
        .iter()
        .map(|address| SanType::IpAddress(*address))
        .collect();
    if let Some(host) = &names.host {
        params.subject_alt_names.push(SanType::DnsName(
            host.clone()
                .try_into()
                .map_err(|_error| StoreLanError::Certificate("the host name is not a DNS name"))?,
        ));
    }
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = at(now_secs.saturating_sub(CLOCK_SKEW_SECS))?;
    let not_after_secs = now_secs.saturating_add(LEAF_VALIDITY_SECS);
    params.not_after = at(not_after_secs)?;

    let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|_error| StoreLanError::Certificate("the leaf's key could not be made"))?;
    let leaf = params
        .signed_by(&leaf_key, &intermediate_issuer(store_id, key))
        .map_err(|_error| StoreLanError::Certificate("the leaf could not be signed"))?;
    let minted = MintedLeaf {
        chain: vec![leaf.der().clone(), intermediate.into_owned()],
        key_pkcs8_der: Zeroizing::new(leaf_key.serialize_der()),
        names: names.clone(),
        not_after_secs,
    };
    for dialled in names.dialled() {
        if !chains_to(&root, &minted.chain, &dialled, now_secs) {
            return Err(StoreLanError::Certificate(
                "the leaf does not chain to the root for a name it carries",
            ));
        }
    }
    Ok(minted)
}

/// Whether `chain` (leaf first) verifies for `name` against `root`, exactly as a device's `WebPKI`
/// verifier would check it, name constraints included.
#[must_use]
pub fn chains_to(
    root: &CertificateDer<'_>,
    chain: &[CertificateDer<'static>],
    name: &str,
    now_secs: i64,
) -> bool {
    let mut roots = RootCertStore::empty();
    if roots.add(root.clone().into_owned()).is_err() {
        return false;
    }
    let Ok(verifier) =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::new(default_provider()))
            .build()
    else {
        return false;
    };
    let (Some(leaf), Ok(server_name), Ok(now)) = (
        chain.first(),
        ServerName::try_from(name.to_owned()),
        u64::try_from(now_secs),
    ) else {
        return false;
    };
    verifier
        .verify_server_cert(
            leaf,
            chain.get(1..).unwrap_or_default(),
            &server_name,
            &[],
            UnixTime::since_unix_epoch(core::time::Duration::from_secs(now)),
        )
        .is_ok()
}
