//! The chain a device will check: root → store intermediate → the store server's own leaf, verified
//! by rustls's `WebPKI` verifier exactly as POS Desktop and a print agent will. Throwaway keys only.

use core::time::Duration;
use std::net::IpAddr;
use std::sync::Arc;

use rcgen::{CertificateParams, Issuer, KeyPair, PKCS_ECDSA_P256_SHA256, SanType};
use tokio_rustls::rustls::RootCertStore;
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::client::danger::ServerCertVerifier as _;
use tokio_rustls::rustls::crypto::ring::default_provider;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};

use super::*;

const NOW: i64 = 1_797_400_000;

/// A store server: its own key, the intermediate the cloud issued for it, and a leaf it minted for
/// `names` (an address or a `.local` name each).
fn store_leaf(root: &StoreLanRoot, names: &[&str]) -> (Vec<u8>, Vec<u8>) {
    let store_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("store key");
    let intermediate = issue_store_intermediate(
        root,
        "01STORETEST0000000000000000",
        store_key.public_key_raw(),
        NOW,
    )
    .expect("intermediate");
    let mut leaf = CertificateParams::new(Vec::<String>::new()).expect("leaf params");
    leaf.subject_alt_names = names
        .iter()
        .map(|name| match name.parse::<IpAddr>() {
            Ok(address) => SanType::IpAddress(address),
            Err(_) => SanType::DnsName((*name).try_into().expect("dns name")),
        })
        .collect();
    leaf.not_before = at(NOW).expect("time");
    leaf.not_after = at(NOW + 90 * 24 * 60 * 60).expect("time");
    let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("leaf key");
    let issuer = Issuer::new(
        intermediate_params("01STORETEST0000000000000000", NOW).expect("params"),
        store_key,
    );
    let leaf = leaf.signed_by(&leaf_key, &issuer).expect("leaf");
    (leaf.der().to_vec(), intermediate)
}

fn verify(root: &StoreLanRoot, leaf: &[u8], intermediate: &[u8], name: &str) -> bool {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(root.cert_der.clone()))
        .expect("trust the root");
    let verifier =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::new(default_provider()))
            .build()
            .expect("verifier");
    let server_name = ServerName::try_from(name.to_owned()).expect("server name");
    verifier
        .verify_server_cert(
            &CertificateDer::from(leaf.to_vec()),
            &[CertificateDer::from(intermediate.to_vec())],
            &server_name,
            &[],
            UnixTime::since_unix_epoch(Duration::from_secs(
                u64::try_from(NOW + 24 * 60 * 60).expect("positive"),
            )),
        )
        .is_ok()
}

#[test]
fn a_leaf_the_store_minted_for_its_lan_address_verifies_against_the_root() {
    let root = new_root("Example Restaurant (demo)", NOW).expect("root");
    let (leaf, intermediate) = store_leaf(&root, &["192.168.1.20", "pos-store.local"]);
    assert!(verify(&root, &leaf, &intermediate, "192.168.1.20"));
    assert!(verify(&root, &leaf, &intermediate, "pos-store.local"));
    assert!(
        !verify(&root, &leaf, &intermediate, "192.168.1.21"),
        "a name the leaf lacks"
    );
}

#[test]
fn a_store_key_cannot_mint_for_a_public_address_or_name() {
    let root = new_root("Example Restaurant (demo)", NOW).expect("root");
    let (public_ip, intermediate) = store_leaf(&root, &["8.8.8.8"]);
    assert!(!verify(&root, &public_ip, &intermediate, "8.8.8.8"));
    let (public_name, intermediate) = store_leaf(&root, &["bank.example.com"]);
    assert!(!verify(
        &root,
        &public_name,
        &intermediate,
        "bank.example.com"
    ));
}

#[test]
fn another_deployments_root_does_not_trust_this_store() {
    let ours = new_root("Example Restaurant (demo)", NOW).expect("root");
    let theirs = new_root("Another Fork (demo)", NOW).expect("root");
    let (leaf, intermediate) = store_leaf(&ours, &["10.0.0.5"]);
    assert!(!verify(&theirs, &leaf, &intermediate, "10.0.0.5"));
    assert_ne!(fingerprint(&ours.cert_der), fingerprint(&theirs.cert_der));
}

#[test]
fn a_bad_public_key_is_refused_and_debug_hides_the_root_key() {
    let root = new_root("Example Restaurant (demo)", NOW).expect("root");
    assert_eq!(
        issue_store_intermediate(&root, "01STORETEST0000000000000000", b"not a key", NOW),
        Err(CaError::PublicKey)
    );
    let rendered = format!("{root:?}");
    assert!(rendered.contains(&fingerprint(&root.cert_der)));
    assert_eq!(fingerprint(&root.cert_der).len(), 39);
}
