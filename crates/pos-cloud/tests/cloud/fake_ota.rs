// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory update artifacts and the bytes behind them, and the applications their tests run on.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::auth::apikey::Scope;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_ports::PortError;
use pos_proto::time::Timestamp;
use sha2::Sha256;

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, app_full, clock, issue_store_key, store_id,
    tenant,
};

/// The router with the OTA levers merged in ([ADR-0052](../../../docs/adr/0052-ota-rollout-config.md),
/// ADR-0078) — the rollout publish/halt/read and the placement publish/read.
pub(crate) fn ota_app(admin: FakeAdmin, config_trees: FakeConfigTrees) -> axum::Router {
    ota_app_hosting(admin, config_trees, &["1.4.0"])
}

/// The OTA levers, with `hosted` releases already in the registry.
///
/// A rollout naming a version the cloud does not host is refused ([ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md)
/// Amendment 2), so a test about *publishing* has to host its version first. Pass an empty slice to
/// exercise the refusal itself.
pub(crate) fn ota_app_hosting(
    admin: FakeAdmin,
    config_trees: FakeConfigTrees,
    hosted: &[&str],
) -> axum::Router {
    let app = app_full(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
    );
    let releases = FakeOtaArtifacts::default();
    for release in hosted {
        releases
            .artifacts
            .lock()
            .expect("the artifact list is not poisoned")
            .push(pos_cloud::ota::ReleaseArtifact {
                release: (*release).to_owned(),
                target: pos_cloud::ota::TargetTriple::parse(TEST_TARGET).expect("a triple"),
                size_bytes: 4,
                sha256: "00".repeat(32),
                recorded_at: Timestamp::from_milliseconds_since_epoch(1_777_000_000_000)
                    .expect("a valid timestamp"),
            });
    }
    http::router(app).merge(http::ota_config_router(
        config_trees,
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
        releases,
        Arc::new(pos_cloud::einvoice::symbols::InMemorySymbolLedger::default()),
    ))
}

/// The OTA levers with a real trail behind them, for the tests that assert what a bump *recorded*
/// rather than what it wrote. `ota_app` uses a no-op recorder, which is fine for the routes whose
/// evidence is the config tree and useless for the ones whose evidence is the audit entry.
pub(crate) fn ota_app_with_audit(
    admin: FakeAdmin,
    config_trees: FakeConfigTrees,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let app = app_full(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
    );
    http::router(app).merge(http::ota_config_router(
        config_trees,
        admin,
        clock(),
        audit,
        FakeOtaArtifacts::default(),
        Arc::new(pos_cloud::einvoice::symbols::InMemorySymbolLedger::default()),
    ))
}

/// An object store held in memory, so the route can be exercised without Garage.
#[derive(Clone, Default)]
pub(crate) struct FakeBlobs {
    pub(crate) objects: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl FakeBlobs {
    pub(crate) fn put_now(&self, key: &str, body: &[u8]) {
        self.objects
            .lock()
            .expect("the blob map is not poisoned")
            .insert(key.to_owned(), body.to_vec());
    }
}

impl pos_ports::blob_store::BlobStore for FakeBlobs {
    async fn put(
        &self,
        key: &pos_ports::blob_store::BlobKey,
        body: &[u8],
    ) -> Result<(), PortError> {
        self.put_now(key.as_str(), body);
        Ok(())
    }

    async fn get(
        &self,
        key: &pos_ports::blob_store::BlobKey,
    ) -> Result<Option<Vec<u8>>, PortError> {
        Ok(self
            .objects
            .lock()
            .expect("the blob map is not poisoned")
            .get(key.as_str())
            .cloned())
    }

    async fn delete(&self, key: &pos_ports::blob_store::BlobKey) -> Result<(), PortError> {
        self.objects
            .lock()
            .expect("the blob map is not poisoned")
            .remove(key.as_str());
        Ok(())
    }

    async fn list(
        &self,
        prefix: &pos_ports::blob_store::BlobKey,
    ) -> Result<Vec<pos_ports::blob_store::BlobKey>, PortError> {
        let objects = self.objects.lock().expect("the blob map is not poisoned");
        let mut keys: Vec<_> = objects
            .keys()
            .filter(|key| key.starts_with(prefix.as_str()))
            .filter_map(|key| pos_ports::blob_store::BlobKey::parse(key).ok())
            .collect();
        keys.sort();
        Ok(keys)
    }
}

/// A release registry holding whatever a test recorded.
#[derive(Clone, Default)]
pub(crate) struct FakeOtaArtifacts {
    artifacts: Arc<Mutex<Vec<pos_cloud::ota::ReleaseArtifact>>>,
}

impl pos_cloud::ota::ArtifactStore for FakeOtaArtifacts {
    async fn record_artifact(
        &self,
        artifact: &pos_cloud::ota::ReleaseArtifact,
    ) -> Result<pos_cloud::ota::RecordOutcome, pos_cloud::ota::ArtifactStoreError> {
        let mut artifacts = self
            .artifacts
            .lock()
            .expect("the artifact list is not poisoned");
        let stored = artifacts
            .iter()
            .find(|held| held.release == artifact.release && held.target == artifact.target)
            .map(|held| held.sha256.clone());
        // The fake consults the same pure rule the adapter does, as the port's doc asks: otherwise
        // "re-uploading different bytes is refused" would be a claim only the SQL could break.
        let outcome = pos_cloud::ota::admit_artifact(stored.as_deref(), artifact)?;
        if outcome == pos_cloud::ota::RecordOutcome::Recorded {
            artifacts.push(artifact.clone());
        }
        Ok(outcome)
    }

    async fn find_artifact(
        &self,
        release: &str,
        target: &pos_cloud::ota::TargetTriple,
    ) -> Result<Option<pos_cloud::ota::ReleaseArtifact>, pos_cloud::ota::ArtifactStoreError> {
        Ok(self
            .artifacts
            .lock()
            .expect("the artifact list is not poisoned")
            .iter()
            .find(|artifact| artifact.release == release && &artifact.target == target)
            .cloned())
    }

    async fn list_artifacts(
        &self,
        release: &str,
    ) -> Result<Vec<pos_cloud::ota::ReleaseArtifact>, pos_cloud::ota::ArtifactStoreError> {
        Ok(self
            .artifacts
            .lock()
            .expect("the artifact list is not poisoned")
            .iter()
            .filter(|artifact| artifact.release == release)
            .cloned()
            .collect())
    }
}

/// The target every artifact test uses.
pub(crate) const TEST_TARGET: &str = "x86_64-unknown-linux-gnu";

/// Records a release whose bytes are `body`, and stores both blobs, so the route has something to
/// serve. Returns the router under test and the token a store presents.
pub(crate) fn artifact_fixture(
    body: &[u8],
    signature: &[u8],
    scopes: &[Scope],
) -> (axum::Router, String, FakeBlobs) {
    use sha2::Digest as _;
    let keys = FakeKeys::default();
    let token = issue_store_key(&keys, tenant(), store_id(), scopes);
    let target = pos_cloud::ota::TargetTriple::parse(TEST_TARGET).expect("a valid triple");
    let blobs = FakeBlobs::default();
    blobs.put_now(
        pos_cloud::ota::artifact_key("1.4.0", &target, pos_cloud::ota::ArtifactKind::Binary)
            .expect("a valid key")
            .as_str(),
        body,
    );
    blobs.put_now(
        pos_cloud::ota::artifact_key("1.4.0", &target, pos_cloud::ota::ArtifactKind::Signature)
            .expect("a valid key")
            .as_str(),
        signature,
    );
    let releases = FakeOtaArtifacts::default();
    releases
        .artifacts
        .lock()
        .expect("the artifact list is not poisoned")
        .push(pos_cloud::ota::ReleaseArtifact {
            release: "1.4.0".to_owned(),
            target,
            size_bytes: i64::try_from(body.len()).expect("a representable size"),
            sha256: Sha256::digest(body)
                .iter()
                .fold(String::new(), |mut hex, byte| {
                    use core::fmt::Write as _;
                    let _ = write!(hex, "{byte:02x}");
                    hex
                }),
            recorded_at: Timestamp::from_milliseconds_since_epoch(1_777_000_000_000)
                .expect("a representable instant"),
        });
    let router = http::ota_artifact_router(keys, clock(), blobs.clone(), releases);
    (router, token, blobs)
}

/// The body a store posts: a release tag and the architecture it runs.
pub(crate) fn artifact_body(release: &str, arch: &str) -> serde_json::Value {
    serde_json::json!({ "release": release, "arch": arch })
}
