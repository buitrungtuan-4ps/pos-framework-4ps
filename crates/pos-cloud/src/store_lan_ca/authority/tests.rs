//! The CA at work over memory rows and a throwaway environment key: the root is made once and
//! stored only wrapped, each issue reuses it and is recorded, and a bad key is refused.

use pos_fakes::FakeClock;
use pos_proto::time::Timestamp;
use rcgen::{KeyPair, PKCS_ECDSA_P256_SHA256};

use super::*;
use crate::keys::EnvironmentKeys;

const NOW_MS: i64 = 1_797_400_000_000;

fn tenant() -> TenantId {
    "01JTENANT00000000000000000".parse().expect("tenant")
}

fn store(n: u8) -> StoreId {
    format!("01JSTRE00000000000000000{n:02}")
        .parse()
        .expect("store")
}

fn authority(
    store: MemoryStoreLanCa,
) -> StoreLanAuthority<EnvironmentKeys, MemoryStoreLanCa, FakeClock> {
    authority_under(store, 7)
}

fn authority_under(
    store: MemoryStoreLanCa,
    key: u8,
) -> StoreLanAuthority<EnvironmentKeys, MemoryStoreLanCa, FakeClock> {
    StoreLanAuthority::new(
        EnvironmentKeys::new([(1, [key; 32])]).expect("keeper"),
        store,
        FakeClock::new(Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("now")),
        "Test deployment",
    )
}

fn public_key() -> String {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("store key");
    STANDARD.encode(key.public_key_raw())
}

#[tokio::test]
async fn the_root_is_made_on_first_need_and_stored_only_wrapped() {
    let rows = MemoryStoreLanCa::default();
    let ca = authority(rows.clone());
    assert!(ca.root_facts().await.expect("read").is_none());
    assert!(ca.root_if_made().await.expect("read").is_none());

    let (version, root) = ca.root().await.expect("root");
    assert_eq!(version, 1);
    let stored = rows.newest_root().await.expect("read").expect("stored");
    assert_eq!(stored.cert_der, root.cert_der);
    assert_eq!(stored.keeper_version, 1);
    assert!(
        !stored
            .wrapped_key
            .windows(root.key_pkcs8_der.len())
            .any(|window| window == root.key_pkcs8_der.as_slice()),
        "the database never holds the root's key in the clear"
    );
    assert_eq!(stored.created_at_ms, NOW_MS);
    assert_eq!(stored.not_after_ms, NOW_MS + ROOT_VALIDITY_SECS * 1000);
    let (_, again) = ca.root_if_made().await.expect("read").expect("made");
    assert_eq!(
        again.key_pkcs8_der.as_slice(),
        root.key_pkcs8_der.as_slice()
    );
}

#[tokio::test]
async fn every_issue_reuses_the_one_root_and_records_the_store() {
    let ca = authority(MemoryStoreLanCa::default());
    let first = ca
        .issue(tenant(), store(1), &public_key())
        .await
        .expect("first");
    let second = ca
        .issue(tenant(), store(2), &public_key())
        .await
        .expect("second");
    assert_eq!(first.root_pem, second.root_pem);
    assert_eq!(first.root_fingerprint, second.root_fingerprint);
    assert_ne!(first.intermediate_pem, second.intermediate_pem);
    assert!(
        first
            .intermediate_pem
            .starts_with("-----BEGIN CERTIFICATE-----\n")
    );
    assert_eq!(
        first.intermediate_expiry_time,
        NOW_MS + INTERMEDIATE_VALIDITY_SECS * 1000
    );

    let facts = ca.root_facts().await.expect("read").expect("root");
    assert_eq!(pem_certificate(&facts.cert_der), first.root_pem);
    assert_eq!(fingerprint(&facts.cert_der), first.root_fingerprint);

    let recorded = ca.intermediates(tenant()).await.expect("read");
    assert_eq!(recorded.len(), 2);
    assert!(recorded.iter().all(|row| row.root_version == 1));
}

#[tokio::test]
async fn a_second_instance_uses_the_root_the_first_one_stored() {
    let rows = MemoryStoreLanCa::default();
    let (_, first) = authority(rows.clone()).root().await.expect("root");
    let (_, second) = authority(rows).root().await.expect("root");
    assert_eq!(first.cert_der, second.cert_der);
}

#[tokio::test]
async fn a_key_that_is_not_a_p256_point_is_refused_and_nothing_is_recorded() {
    let ca = authority(MemoryStoreLanCa::default());
    assert!(matches!(
        ca.issue(tenant(), store(1), "not base64!").await,
        Err(AuthorityError::Encoding)
    ));
    assert!(matches!(
        ca.issue(tenant(), store(1), &STANDARD.encode([4_u8; 33]))
            .await,
        Err(AuthorityError::Ca(CaError::PublicKey))
    ));
    assert!(ca.intermediates(tenant()).await.expect("read").is_empty());
}

#[tokio::test]
async fn another_environment_key_cannot_open_the_root() {
    let rows = MemoryStoreLanCa::default();
    authority(rows.clone()).root().await.expect("root");
    assert!(matches!(
        authority_under(rows, 9)
            .issue(tenant(), store(1), &public_key())
            .await,
        Err(AuthorityError::Keeper(_))
    ));
}

#[test]
fn the_long_fingerprint_is_every_byte_in_colon_hex() {
    let long = fingerprint_sha256(b"certificate");
    assert_eq!(long.len(), 95);
    assert_eq!(long.split(':').count(), 32);
    assert!(long.chars().all(|c| c == ':' || c.is_ascii_hexdigit()));
    assert_eq!(
        long.replace(':', "").get(..32),
        Some(fingerprint(b"certificate").replace(' ', "").as_str())
    );
}

#[test]
fn pem_wraps_at_64_characters() {
    let pem = pem_certificate(&[0xAB; 100]);
    let lines: Vec<&str> = pem.lines().collect();
    assert_eq!(lines.first(), Some(&"-----BEGIN CERTIFICATE-----"));
    assert_eq!(lines.last(), Some(&"-----END CERTIFICATE-----"));
    assert!(lines.iter().all(|line| line.len() <= 64));
    assert!(pem_private_key(&[1; 10]).starts_with("-----BEGIN PRIVATE KEY-----\n"));
}
