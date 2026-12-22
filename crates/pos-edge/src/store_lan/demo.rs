// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A throwaway store-LAN chain for a store with no cloud: the demonstration store and the
//! `perf-gate` run over HTTPS
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 6).
//!
//! It is made in memory at start, under a root nobody else holds, and forgotten at exit. Built
//! exactly as POS Cloud builds a store's intermediate, name constraints included, with one
//! addition: loopback (`127.0.0.0/8`), because a demonstration store and the gate are dialled on
//! `127.0.0.1`. A real store's intermediate never permits loopback. Nothing calls this unless
//! `POS_EDGE_DEMO_HTTPS_BIND` is set, and a store with a `cloud_url` never does.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use pos_proto::store_lan::{StoreLanGrant, intermediate_common_name};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, GeneralSubtree,
    IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, PKCS_ECDSA_P256_SHA256, PublicKeyData,
    SignatureAlgorithm,
};

use super::{StoreLanError, StoreLanKey, StoredChain};

const DAY_SECS: i64 = 24 * 60 * 60;

struct RawKey<'a>(&'a [u8]);

impl PublicKeyData for RawKey<'_> {
    fn der_bytes(&self) -> &[u8] {
        self.0
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

fn at(secs: i64) -> Result<time::OffsetDateTime, StoreLanError> {
    time::OffsetDateTime::from_unix_timestamp(secs)
        .map_err(|_error| StoreLanError::Certificate("a validity time is out of range"))
}

fn subnet(address: IpAddr, prefix: u8) -> GeneralSubtree {
    GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(address, prefix))
}

fn pem(der: &[u8]) -> String {
    let body = super::base64(der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in body.as_bytes().chunks(64) {
        out.push_str(core::str::from_utf8(line).unwrap_or_default());
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

/// A root and an intermediate for `key`, made now and valid for a year.
///
/// # Errors
///
/// [`StoreLanError::Certificate`] when a certificate cannot be built.
pub fn throwaway_chain(
    key: &StoreLanKey,
    store_id: &str,
    now_secs: i64,
) -> Result<StoredChain, StoreLanError> {
    let build = |_error| StoreLanError::Certificate("the demonstration chain could not be built");
    let root_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(build)?;
    let mut root = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "POS demonstration store LAN root");
    root.distinguished_name = name;
    root.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
    root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    root.not_before = at(now_secs.saturating_sub(DAY_SECS))?;
    root.not_after = at(now_secs.saturating_add(365 * DAY_SECS))?;
    let root_cert = root.clone().self_signed(&root_key).map_err(build)?;

    let mut intermediate = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, intermediate_common_name(store_id));
    intermediate.distinguished_name = name;
    intermediate.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    intermediate.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    intermediate.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            subnet(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8),
            subnet(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
            subnet(IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16),
            subnet(IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)), 7),
            subnet(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 0)), 8),
            GeneralSubtree::DnsName("local".to_owned()),
        ],
        excluded_subtrees: Vec::new(),
    });
    intermediate.not_before = at(now_secs.saturating_sub(DAY_SECS))?;
    let expiry_secs = now_secs.saturating_add(365 * DAY_SECS);
    intermediate.not_after = at(expiry_secs)?;
    let public = key.key_pair().public_key_raw().to_vec();
    let intermediate_cert = intermediate
        .signed_by(&RawKey(&public), &Issuer::new(root, root_key))
        .map_err(build)?;
    Ok(StoredChain {
        public_key: key.public_key_base64(),
        grant: StoreLanGrant {
            intermediate_pem: pem(intermediate_cert.der()),
            root_pem: pem(root_cert.der()),
            root_fingerprint: String::new(),
            intermediate_expiry_time: expiry_secs.saturating_mul(1000),
        },
    })
}
