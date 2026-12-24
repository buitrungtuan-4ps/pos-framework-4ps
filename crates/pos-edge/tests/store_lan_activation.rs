// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Activation sends the store server's store-LAN public key and keeps the intermediate the cloud
//! returns (ADR-0281 decision 2); a cloud that issues none still activates the box.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use tower::ServiceExt;

use pos_core::activation::{ActivationCode, PAYLOAD_LEN};
use pos_edge::activation_router;
use pos_edge::store_lan::{CHAIN_FILE, StoreLanKey, StoredChain};
use pos_edge::{Edge, EdgeSession, InMemoryReceipts, StoreIdentity};
use pos_fakes::{FakeKeyVault, FakeStore};
use pos_ports::cloud_sync::{ActivationGrant, CloudSync, SignedArtifact, UpdateReport};
use pos_ports::key_vault::{KeyVault as _, SecretName};
use pos_ports::{PortError, PortName, Secret};
use pos_proto::ids::{DeviceId, StoreId};
use pos_proto::store_lan::StoreLanGrant;
use pos_proto::text::ReleaseTag;
use pos_proto::ulid::Ulid;

/// A cloud that accepts one code and, when it has a grant, returns it for any key it is sent.
struct LanCloud {
    accepts: String,
    grant: Option<StoreLanGrant>,
    sent_key: Mutex<Option<String>>,
}

fn unavailable() -> PortError {
    PortError::unavailable(PortName::CloudSync, "not in this test")
}

impl CloudSync for LanCloud {
    async fn activate(&self, activation_code: &str) -> Result<ActivationGrant, PortError> {
        if activation_code == self.accepts {
            Ok(ActivationGrant {
                device_id: DeviceId::new(Ulid::from_u128(0x0DE7)),
                credential: Secret::new(b"posdev_stub_secret".to_vec()),
            })
        } else {
            Err(PortError::permission_denied(PortName::CloudSync, "refused"))
        }
    }

    async fn activate_with_store_lan(
        &self,
        activation_code: &str,
        store_lan_public_key: &str,
    ) -> Result<(ActivationGrant, Option<StoreLanGrant>), PortError> {
        *self.sent_key.lock().expect("lock") = Some(store_lan_public_key.to_owned());
        Ok((self.activate(activation_code).await?, self.grant.clone()))
    }

    async fn fetch_update(&self, _release: &ReleaseTag) -> Result<SignedArtifact, PortError> {
        Err(unavailable())
    }

    async fn report(&self, _report: &UpdateReport) -> Result<(), PortError> {
        Ok(())
    }

    async fn archive_key(&self, _store: StoreId) -> Result<String, PortError> {
        Err(unavailable())
    }

    async fn upload_archive(
        &self,
        _store: StoreId,
        _taken_at: pos_proto::time::Timestamp,
        _archive: &[u8],
    ) -> Result<(), PortError> {
        Err(unavailable())
    }
}

fn grant() -> StoreLanGrant {
    StoreLanGrant {
        intermediate_pem: "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n"
            .to_owned(),
        root_pem: "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n".to_owned(),
        root_fingerprint: "AAAA BBBB CCCC DDDD EEEE FFFF 0000 1111".to_owned(),
        intermediate_expiry_time: 1_900_000_000_000,
    }
}

async fn activate(
    grant: Option<StoreLanGrant>,
    dir: &std::path::Path,
) -> (StatusCode, Arc<FakeKeyVault>, Arc<LanCloud>) {
    let code = ActivationCode::from_entropy([9; PAYLOAD_LEN])
        .as_str()
        .to_owned();
    let edge = Arc::new(
        Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(3))),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("edge composes"),
    );
    let vault = Arc::new(FakeKeyVault::new());
    let cloud = Arc::new(LanCloud {
        accepts: code.clone(),
        grant,
        sent_key: Mutex::new(None),
    });
    let origins = Arc::new(pos_edge::origins::Origins::new());
    let router = activation_router(
        edge,
        Arc::clone(&cloud),
        Arc::clone(&vault),
        None,
        &origins,
        None,
        Some(dir.to_path_buf()),
    );
    let response = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/activate")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!("{{\"code\":\"{code}\"}}")))
                .expect("request"),
        )
        .await
        .expect("response");
    (response.status(), vault, cloud)
}

fn fresh_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pos-edge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory");
    dir
}

#[tokio::test]
async fn activation_sends_only_the_public_key_and_keeps_the_intermediate() {
    let dir = fresh_dir("lan-activate");
    let (status, vault, cloud) = activate(Some(grant()), &dir).await;
    assert_eq!(status, StatusCode::OK);

    let key = StoreLanKey::load_or_create(&*vault).await.expect("the key");
    let sent = cloud.sent_key.lock().expect("lock").clone();
    assert_eq!(sent.as_deref(), Some(key.public_key_base64().as_str()));
    let private = vault
        .load(SecretName::StoreLanKey)
        .await
        .expect("read")
        .expect("kept in the vault");
    assert_ne!(
        sent.as_deref().map(str::as_bytes),
        Some(private.expose()),
        "the private key never travels"
    );

    let stored: StoredChain =
        serde_json::from_slice(&std::fs::read(dir.join(CHAIN_FILE)).expect("written"))
            .expect("parses");
    assert_eq!(stored.grant, grant());
    assert_eq!(stored.public_key, key.public_key_base64());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_cloud_that_issues_nothing_still_activates_the_box() {
    let dir = fresh_dir("lan-activate-none");
    let (status, vault, _cloud) = activate(None, &dir).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        vault
            .load(SecretName::DeviceCredential)
            .await
            .expect("read")
            .is_some()
    );
    assert!(!dir.join(CHAIN_FILE).exists());
    let _ = std::fs::remove_dir_all(&dir);
}
