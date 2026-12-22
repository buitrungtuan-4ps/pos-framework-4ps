//! The store server's key, intermediate and leaf, against a throwaway root and intermediate built
//! exactly as POS Cloud builds them (name constraints included). Throwaway keys only.

use core::net::{IpAddr, Ipv4Addr};

use pos_fakes::{FakeClock, FakeCloudSync, FakeKeyVault};
use pos_ports::key_vault::{KeyVault as _, SecretName};
use pos_proto::store_lan::{StoreLanGrant, intermediate_common_name};
use pos_proto::time::Timestamp;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, GeneralSubtree,
    IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, PKCS_ECDSA_P256_SHA256, PublicKeyData,
    SignatureAlgorithm,
};
use tokio_rustls::rustls::pki_types::CertificateDer;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;

use super::leaf::{LanNames, MintedLeaf, chains_to, mint};
use super::renew::{Renewal, renew_once};
use super::*;

const STORE: &str = "01JSTRE0000000000000000001";
const NOW: i64 = 1_797_400_000;
const DAY: i64 = 24 * 60 * 60;

struct RawKey<'a>(&'a [u8]);

impl PublicKeyData for RawKey<'_> {
    fn der_bytes(&self) -> &[u8] {
        self.0
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

fn at(secs: i64) -> time::OffsetDateTime {
    time::OffsetDateTime::from_unix_timestamp(secs).expect("time")
}

fn pem(der: &[u8]) -> String {
    let body = base64(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|line| core::str::from_utf8(line).expect("ascii"))
        .collect();
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        lines.join("\n")
    )
}

/// A root and the intermediate for `key`, as POS Cloud makes them.
fn grant_for(key: &StoreLanKey) -> StoreLanGrant {
    let root_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("root key");
    let mut root = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "Test store LAN root");
    root.distinguished_name = name;
    root.is_ca = IsCa::Ca(BasicConstraints::Constrained(1));
    root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    root.not_before = at(NOW - DAY);
    root.not_after = at(NOW + 3650 * DAY);
    let root_cert = root.clone().self_signed(&root_key).expect("root");

    let mut intermediate = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, intermediate_common_name(STORE));
    intermediate.distinguished_name = name;
    intermediate.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    intermediate.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    intermediate.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)),
                8,
            )),
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)),
                16,
            )),
            GeneralSubtree::DnsName("local".to_owned()),
        ],
        excluded_subtrees: Vec::new(),
    });
    intermediate.not_before = at(NOW - DAY);
    intermediate.not_after = at(NOW + 365 * DAY);
    let public = key.key_pair().public_key_raw().to_vec();
    let intermediate_cert = intermediate
        .signed_by(&RawKey(&public), &Issuer::new(root, root_key))
        .expect("intermediate");
    StoreLanGrant {
        intermediate_pem: pem(intermediate_cert.der()),
        root_pem: pem(root_cert.der()),
        root_fingerprint: "TEST".to_owned(),
        intermediate_expiry_time: (NOW + 365 * DAY) * 1000,
    }
}

async fn key() -> StoreLanKey {
    StoreLanKey::load_or_create(&FakeKeyVault::default())
        .await
        .expect("a key")
}

fn chain(key: &StoreLanKey) -> StoredChain {
    StoredChain {
        public_key: key.public_key_base64(),
        grant: grant_for(key),
    }
}

fn root_of(chain: &StoredChain) -> CertificateDer<'static> {
    CertificateDer::from_pem_slice(chain.grant.root_pem.as_bytes()).expect("root")
}

fn names(addresses: &[[u8; 4]], host: Option<&str>) -> LanNames {
    LanNames::from_candidates(
        addresses
            .iter()
            .map(|octets| IpAddr::V4(Ipv4Addr::from(*octets))),
        host,
    )
}

#[tokio::test]
async fn the_key_is_made_once_and_kept_in_the_vault() {
    let vault = FakeKeyVault::default();
    let first = StoreLanKey::load_or_create(&vault).await.expect("made");
    let again = StoreLanKey::load_or_create(&vault).await.expect("loaded");
    assert_eq!(first.public_key_base64(), again.public_key_base64());
    assert!(
        vault
            .load(SecretName::StoreLanKey)
            .await
            .expect("read")
            .is_some()
    );
    assert_eq!(first.public_key_base64().len(), 88, "65 bytes, base64");
    assert!(!format!("{first:?}").contains(&first.public_key_base64()));
}

#[test]
fn base64_is_the_standard_alphabet_with_padding() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
}

#[tokio::test]
async fn a_leaf_chains_to_the_root_for_every_name_it_carries() {
    let key = key().await;
    let chain = chain(&key);
    let lan = names(&[[192, 168, 1, 20], [10, 0, 0, 5]], Some("Till-PC"));
    let leaf = mint(&key, &chain, STORE, &lan, NOW).expect("a leaf");
    assert_eq!(
        lan.dialled(),
        ["10.0.0.5", "192.168.1.20", "till-pc.local"],
        "private addresses and the host as a .local name"
    );
    for name in lan.dialled() {
        assert!(
            chains_to(&root_of(&chain), &leaf.chain, &name, NOW),
            "{name}"
        );
    }
    assert_eq!(leaf.chain.len(), 2, "the leaf, then the intermediate");
    assert_eq!(leaf.not_after_secs, NOW + 90 * DAY);
    assert!(
        !chains_to(&root_of(&chain), &leaf.chain, "192.168.1.21", NOW),
        "a name the leaf does not carry"
    );
}

#[tokio::test]
async fn name_constraints_keep_public_names_out_of_a_leaf() {
    // Only private addresses and `.local` reach a leaf.
    let lan = LanNames::from_candidates(
        [
            IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)),
        ],
        Some("shop.example.com"),
    );
    assert_eq!(lan.dialled(), ["192.168.1.20", "shop.local"]);

    // And a leaf that named a public address anyway is refused by the intermediate's constraints,
    // so `mint` never hands one over.
    let key = key().await;
    let chain = chain(&key);
    let mut public = lan.clone();
    public
        .addresses
        .insert(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)));
    assert!(matches!(
        mint(&key, &chain, STORE, &public, NOW),
        Err(StoreLanError::Certificate(_))
    ));
    assert!(matches!(
        mint(&key, &chain, STORE, &LanNames::default(), NOW),
        Err(StoreLanError::Certificate(_))
    ));
}

#[tokio::test]
async fn another_keys_intermediate_cannot_vouch_for_this_store_servers_leaf() {
    let key = key().await;
    let stranger = key_from_fresh_vault().await;
    let chain = chain(&stranger);
    assert!(matches!(
        mint(&key, &chain, STORE, &names(&[[192, 168, 1, 20]], None), NOW),
        Err(StoreLanError::Certificate(_))
    ));
}

async fn key_from_fresh_vault() -> StoreLanKey {
    StoreLanKey::load_or_create(&FakeKeyVault::default())
        .await
        .expect("a key")
}

#[tokio::test]
async fn a_changed_address_or_thirty_days_left_mints_again() {
    let key = key().await;
    let chain = chain(&key);
    let lan = names(&[[192, 168, 1, 20]], Some("till-pc"));
    let leaf: MintedLeaf = mint(&key, &chain, STORE, &lan, NOW).expect("a leaf");
    assert!(!leaf.needs_reminting(&lan, NOW + DAY));
    assert!(
        leaf.needs_reminting(&names(&[[192, 168, 1, 77]], Some("till-pc")), NOW + DAY),
        "a DHCP lease moved"
    );
    assert!(!leaf.needs_reminting(&lan, NOW + 59 * DAY));
    assert!(
        leaf.needs_reminting(&lan, NOW + 60 * DAY),
        "30 days or fewer remain"
    );
    let again = mint(
        &key,
        &chain,
        STORE,
        &names(&[[192, 168, 1, 77]], Some("till-pc")),
        NOW + DAY,
    )
    .expect("a new leaf");
    assert!(chains_to(
        &root_of(&chain),
        &again.chain,
        "192.168.1.77",
        NOW + DAY
    ));
}

#[tokio::test]
async fn the_chain_file_is_kept_for_its_key_and_renewed_at_sixty_days() {
    let key = key().await;
    let directory = std::env::temp_dir().join(format!("pos-edge-store-lan-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a directory");
    let path = chain_path(&directory);
    let _ = std::fs::remove_file(&path);
    assert!(load_chain(&path, &key).is_none());
    let grant = grant_for(&key);
    save_chain(&path, &key, &grant).expect("written");
    let held = load_chain(&path, &key).expect("read back");
    assert_eq!(held.grant, grant);
    assert!(
        load_chain(&path, &key_from_fresh_vault().await).is_none(),
        "a chain issued for another key is not used"
    );

    let expiry = grant.intermediate_expiry_time;
    assert!(needs_renewal(None, 0));
    assert!(!needs_renewal(Some(&held), expiry - 61 * DAY * 1000));
    assert!(needs_renewal(Some(&held), expiry - 60 * DAY * 1000));
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test]
async fn the_renewal_asks_only_when_needed_and_survives_a_cloud_with_no_ca() {
    let key = key().await;
    let directory =
        std::env::temp_dir().join(format!("pos-edge-store-lan-renew-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("a directory");
    let path = chain_path(&directory);
    let _ = std::fs::remove_file(&path);
    let store: pos_proto::ids::StoreId = STORE.parse().expect("store");
    let clock = FakeClock::new(Timestamp::from_milliseconds_since_epoch(NOW * 1000).expect("now"));

    assert_eq!(
        renew_once(&FakeCloudSync::new(), &clock, store, &key, &path).await,
        Renewal::Failed,
        "a cloud with no CA issues nothing, and the store carries on"
    );
    let cloud = FakeCloudSync::issuing_store_lan(grant_for(&key));
    assert_eq!(
        renew_once(&cloud, &clock, store, &key, &path).await,
        Renewal::Renewed
    );
    assert_eq!(
        renew_once(&cloud, &clock, store, &key, &path).await,
        Renewal::Current
    );
    let _ = std::fs::remove_dir_all(&directory);
}
