// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The over-the-air path from a published config node to a swapped binary (roadmap v3 **R4** +
//! **R5-d**, [ADR-0055](../../../docs/adr/0055-edge-ota-updater.md) Amendment 1).
//!
//! `tests/ota.rs` proves the *orchestration* against a recording installer: the order of the steps,
//! and that verification gates the disk. This file proves the *wiring* — the part that did not exist
//! until R5, and the reason roadmap v3 indicts this program for merging written, tested, unreachable
//! code:
//!
//! * the rollout is read out of the **published `fleet_update` node**, through the same
//!   `session_from_config` the config-pull loop uses, rather than assembled by the test;
//! * the placement comes from the **published `device_ota` node**;
//! * the install runs against the **real [`SystemdInstaller`]** on a real directory, so the symlink
//!   swap, the database backup and the boot marker are what is asserted rather than a fake's call
//!   log;
//! * a restart is **asked for**, because an installed binary is not a running one until then.
//!
//! What is still not exercised here is the one thing a temporary directory cannot do: prove that
//! `systemd` restarts into the retargeted symlink and the store comes back trading. That is the
//! real-box step `docs/gate-register.md` tracks.
//!
//! Unix-only, because it asserts on a symlink and a permission bit. The Windows store installer is
//! roadmap **E4**; `installer.rs` keeps both operating-system primitives behind one pair of
//! functions so that slice is those two and a service manager, not a second copy of the swap logic.
#![cfg(unix)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pos_core::business_date::CutoffHour;
use pos_core::decision::Actor;
use pos_core::ota::{ReleaseVersion, SelfTest};
use pos_edge::config_client::session_from_config;
use pos_edge::{
    BootStanding, Edge, EdgeSession, InMemoryLease, InMemoryOtaState, InMemoryReceipts,
    NoUpdateLayout, OtaClient, OtaStateAuthority, RestartRequest, StoreIdentity, SystemClock,
    SystemdInstaller, TickOutcome, UpdateInstaller, UpdateOutcome, confirm_boot,
};
use pos_fakes::{FakeCloudSync, FakeSigner, FakeStore};
use pos_proto::ClockSource as _;
use pos_proto::ids::{DeviceId, EmployeeId, StoreId, TableId};
use pos_proto::ulid::Ulid;
use tempfile::TempDir;

/// A cloud that records the reports it is handed, so a test can assert one was actually sent.
///
/// [`FakeCloudSync`] is stateless and cannot answer "was a report sent?"; the two other methods
/// delegate to it so this fake differs from the shared one in exactly one respect.
#[derive(Debug, Default)]
struct RecordingCloud {
    reports: std::sync::Mutex<Vec<pos_ports::cloud_sync::UpdateReport>>,
}

impl RecordingCloud {
    fn reports(&self) -> Vec<pos_ports::cloud_sync::UpdateReport> {
        self.reports.lock().expect("lock").clone()
    }
}

impl pos_ports::cloud_sync::CloudSync for RecordingCloud {
    async fn activate(
        &self,
        activation_code: &str,
    ) -> Result<pos_ports::cloud_sync::ActivationGrant, pos_ports::PortError> {
        FakeCloudSync::new().activate(activation_code).await
    }

    async fn fetch_update(
        &self,
        release: &pos_proto::text::ReleaseTag,
    ) -> Result<pos_ports::cloud_sync::SignedArtifact, pos_ports::PortError> {
        FakeCloudSync::new().fetch_update(release).await
    }

    async fn report(
        &self,
        report: &pos_ports::cloud_sync::UpdateReport,
    ) -> Result<(), pos_ports::PortError> {
        self.reports.lock().expect("lock").push(report.clone());
        Ok(())
    }

    async fn archive_key(&self, _store: StoreId) -> Result<String, pos_ports::PortError> {
        // OTA wiring never archives. `unavailable` rather than a made-up key, so a future test
        // that reaches here fails loudly instead of sealing under a stub's invention.
        Err(pos_ports::PortError::unavailable(
            pos_ports::PortName::CloudSync,
            "this stub cloud stores no archives",
        ))
    }

    async fn upload_archive(
        &self,
        _store: StoreId,
        _taken_at: pos_proto::time::Timestamp,
        _archive: &[u8],
    ) -> Result<(), pos_ports::PortError> {
        Err(pos_ports::PortError::unavailable(
            pos_ports::PortName::CloudSync,
            "this stub cloud stores no archives",
        ))
    }
}

/// A restart requester that counts, standing in for the process exiting.
#[derive(Debug, Default)]
struct CountingRestart {
    asked: AtomicUsize,
}

impl CountingRestart {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }
}

impl RestartRequest for CountingRestart {
    fn request_restart(&self) {
        self.asked.fetch_add(1, Ordering::Relaxed);
    }
}

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x570E))
}

/// The store's cloud-published configuration: a rollout of the release the fake cloud serves, to the
/// whole fleet, signed by the key this "binary" trusts — and a placement for this box.
///
/// The `signing_key_id` is [`FakeSigner::key`]`(1)`'s, spelled as the node spells it: sixteen hex
/// digits. The `target_version` is **bare**, as the cloud publishes it and as the binary reports its
/// own (ADR-0088 Amendment 2) — that one string is what a release is called everywhere.
fn published_config(target: &str, rollout_percent: u8) -> serde_json::Value {
    serde_json::json!({
        "fleet_update": {
            "target_version": target,
            "min_ring": "lab",
            "rollout_percent": rollout_percent,
            "signing_key_id": "0101010101010101",
        },
        "device_ota": { "ring": "fleet", "canary_bucket": 0 },
    })
}

/// An edge whose live session is what `document` publishes — the config-pull loop's own apply step,
/// so nothing here reaches past the wire to set a field by hand.
fn edge_with(document: &serde_json::Value) -> Arc<Edge<FakeStore>> {
    let edge = Arc::new(
        Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator"),
    );
    edge.apply_session(session_from_config(&edge.session(), document));
    edge
}

/// A box laid out for over-the-air updates: `bin/current` on `slot-a`, holding a runnable program.
fn laid_out(root: &Path) -> SystemdInstaller {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let slot = bin.join("slot-a");
    std::fs::write(&slot, b"#!/bin/sh\nexit 0\n").expect("slot-a");
    std::fs::set_permissions(&slot, std::fs::Permissions::from_mode(0o755)).expect("mode");
    std::os::unix::fs::symlink("slot-a", bin.join("current")).expect("current");
    let database = root.join("store.sqlite");
    std::fs::write(&database, b"the store as it was").expect("database");
    SystemdInstaller::new(bin, database)
}

/// The loop under test, over the faithful fake cloud and a store nobody is in.
fn client(
    document: &serde_json::Value,
    installer: SystemdInstaller,
    restart: Arc<CountingRestart>,
) -> OtaClient<
    FakeCloudSync,
    FakeSigner,
    SystemdInstaller,
    InMemoryOtaState,
    InMemoryLease,
    FakeStore,
    Arc<CountingRestart>,
> {
    client_over(edge_with(document), installer, restart)
}

/// [`client`] over `edge`.
fn client_over(
    edge: Arc<Edge<FakeStore>>,
    installer: SystemdInstaller,
    restart: Arc<CountingRestart>,
) -> OtaClient<
    FakeCloudSync,
    FakeSigner,
    SystemdInstaller,
    InMemoryOtaState,
    InMemoryLease,
    FakeStore,
    Arc<CountingRestart>,
> {
    OtaClient::new(
        FakeCloudSync::new(),
        FakeSigner::new(),
        installer,
        vec![FakeSigner::key(1)],
        InMemoryOtaState::new(),
        // No `lease` node in these documents, so the store has never been issued a lease and every
        // tick weighs itself `Active` — which is what these tests are about (ADR-0108). The
        // supersession path is exercised in `lease_state`'s own tests.
        InMemoryLease::new(),
        edge,
        store(),
        restart,
    )
}

#[tokio::test]
async fn a_promoted_release_becomes_the_binary_the_service_will_start() {
    // The load-bearing test of the whole slice: a rollout published as configuration ends with a
    // different binary behind `bin/current` and a restart requested. Every link in that chain was
    // present and unreachable before R5.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let restart = Arc::new(CountingRestart::default());
    let document = published_config(FakeCloudSync::KNOWN_RELEASE, 100);
    let ota = client(&document, installer.clone(), Arc::clone(&restart));

    let outcome = ota.tick().await;
    assert_eq!(
        outcome,
        TickOutcome::Decided(UpdateOutcome::Installed {
            version: ReleaseVersion::parse(FakeCloudSync::KNOWN_RELEASE).expect("a version"),
        }),
    );

    let bin = root.path().join("bin");
    assert_eq!(
        std::fs::read_link(bin.join("current")).expect("current"),
        Path::new("slot-b"),
        "the swap happened: the service's ExecStart target now names the other slot"
    );
    assert_eq!(
        std::fs::read(bin.join("slot-b")).expect("the new binary"),
        FakeCloudSync::artifact_bytes(),
        "and it is the artifact the cloud served, byte for byte — the bytes the signature covered"
    );
    assert!(
        root.path().join("store.sqlite.pre-update").exists(),
        "the database was copied before anything was written (roadmap P9)"
    );
    assert_eq!(
        std::fs::read_to_string(bin.join("unconfirmed")).expect("marker"),
        "0",
        "the new version is on trial until it comes up"
    );
    assert_eq!(
        restart.asked(),
        1,
        "an installed binary is not a running one until the process restarts into it"
    );
}

/// A release promoted at lunch waits for the guests: no copy of the database, no swap, no restart.
#[tokio::test(start_paused = true)]
async fn a_promoted_release_waits_while_a_table_is_open() {
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let restart = Arc::new(CountingRestart::default());
    let edge = edge_with(&published_config(FakeCloudSync::KNOWN_RELEASE, 100));
    // Its business day turns twelve hours from now, whatever the hour the test runs at.
    let hours = SystemClock.now().as_milliseconds_since_epoch() / 3_600_000 + 12;
    let mut session = EdgeSession::clone(&edge.session());
    session.cutoff =
        CutoffHour::new(u8::try_from(hours.rem_euclid(24)).expect("an hour")).expect("an hour");
    edge.apply_session(session);
    let waiter = Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    };
    edge.seat_table(waiter, TableId::new(Ulid::from_u128(30)), None)
        .await
        .expect("seats");
    let ota = client_over(edge, installer, Arc::clone(&restart));
    // The server has been up for a while: one just switched on does not wait.
    tokio::time::advance(core::time::Duration::from_secs(3_600)).await;

    assert_eq!(
        ota.tick().await,
        TickOutcome::Decided(UpdateOutcome::Waiting)
    );
    assert_eq!(
        std::fs::read_link(root.path().join("bin").join("current")).expect("current"),
        Path::new("slot-a"),
    );
    assert!(!root.path().join("store.sqlite.pre-update").exists());
    assert_eq!(restart.asked(), 0);

    // The table is still open a day later, and the update waits no longer.
    tokio::time::advance(core::time::Duration::from_secs(24 * 3_600)).await;
    assert!(matches!(
        ota.tick().await,
        TickOutcome::Decided(UpdateOutcome::Installed { .. })
    ));
    assert_eq!(restart.asked(), 1);
}

#[tokio::test]
async fn a_store_with_nothing_published_touches_nothing() {
    // The state of every store until an operator promotes a release, so it has to be silent: no
    // fetch, no backup, no swap, no restart.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let restart = Arc::new(CountingRestart::default());
    let ota = client(
        &serde_json::json!({ "other": true }),
        installer,
        Arc::clone(&restart),
    );

    assert_eq!(ota.tick().await, TickOutcome::NoRollout);
    assert_eq!(
        std::fs::read_link(root.path().join("bin").join("current")).expect("current"),
        Path::new("slot-a"),
    );
    assert!(!root.path().join("store.sqlite.pre-update").exists());
    assert_eq!(restart.asked(), 0);
}

#[tokio::test]
async fn a_placed_store_the_ramp_has_not_reached_waits_without_touching_the_disk() {
    // A rollout at 0 % is published and this box is in the fleet ring: eligible by ring, not yet by
    // ramp. The distinction matters because the alternative — installing anyway — is how a canary
    // stops being a canary.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let restart = Arc::new(CountingRestart::default());
    let document = published_config(FakeCloudSync::KNOWN_RELEASE, 0);
    let ota = client(&document, installer, Arc::clone(&restart));

    assert!(
        matches!(
            ota.tick().await,
            TickOutcome::Decided(UpdateOutcome::Skipped(_))
        ),
        "not this box's turn yet"
    );
    assert!(!root.path().join("store.sqlite.pre-update").exists());
    assert_eq!(restart.asked(), 0);
}

#[tokio::test]
async fn a_halted_rollout_is_not_installed_even_though_the_box_is_eligible() {
    // The console's kill switch, from the published node through to the disk.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let restart = Arc::new(CountingRestart::default());
    let mut document = published_config(FakeCloudSync::KNOWN_RELEASE, 100);
    document["fleet_update"]["halted"] = serde_json::json!(true);
    let ota = client(&document, installer, Arc::clone(&restart));

    assert_eq!(
        ota.tick().await,
        TickOutcome::Decided(UpdateOutcome::Halted),
    );
    assert!(!root.path().join("store.sqlite.pre-update").exists());
    assert_eq!(restart.asked(), 0);
}

#[tokio::test]
async fn a_revoked_signing_key_is_refused_before_the_artifact_is_fetched() {
    // Revocation travels through configuration precisely so a compromised key can stop being
    // accepted without shipping a release that key would sign.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let restart = Arc::new(CountingRestart::default());
    let mut document = published_config(FakeCloudSync::KNOWN_RELEASE, 100);
    document["fleet_update"]["revoked_key_ids"] = serde_json::json!(["0101010101010101"]);
    let ota = client(&document, installer, Arc::clone(&restart));

    assert_eq!(
        ota.tick().await,
        TickOutcome::Decided(UpdateOutcome::Refused),
    );
    assert!(!root.path().join("store.sqlite.pre-update").exists());
    assert_eq!(restart.asked(), 0);
}

#[tokio::test]
async fn a_version_that_failed_its_own_boot_reverts_on_the_next_tick() {
    // The rule ADR-0048 puts above every other, end to end and through the durable authority: this
    // box is running a version whose self-test failed, so it goes back — whatever the rollout says.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    // A previous install: `previous` names slot-a and `current` names slot-b.
    installer.stage_backup().expect("backup");
    installer.apply(b"#!/bin/sh\nexit 0\n").expect("apply");
    installer.commit().expect("commit");
    std::fs::write(root.path().join("store.sqlite"), b"migrated").expect("migrate");

    let restart = Arc::new(CountingRestart::default());
    let document = published_config(FakeCloudSync::KNOWN_RELEASE, 100);
    let ota = client(&document, installer, Arc::clone(&restart));
    // The verdict is recorded against the version this process *is*, which is what makes the rule
    // fire — and why the record has to survive the restart an install performs.
    let running = pos_edge::released().expect("this binary's version parses");
    ota.authority()
        .record_self_test(
            store(),
            SelfTest {
                version: running,
                passed: false,
            },
        )
        .await
        .expect("record");

    assert_eq!(
        ota.tick().await,
        TickOutcome::Decided(UpdateOutcome::RolledBack),
    );
    assert_eq!(
        std::fs::read_link(root.path().join("bin").join("current")).expect("current"),
        Path::new("slot-a"),
        "back on the binary that worked"
    );
    assert_eq!(
        std::fs::read(root.path().join("store.sqlite")).expect("database"),
        b"the store as it was",
        "and on the schema that binary understands"
    );
    assert_eq!(restart.asked(), 1);
}

#[tokio::test]
async fn confirming_a_boot_records_the_pass_the_rollback_rule_reads() {
    // The half a pre-commit self-test cannot do: settle the verdict for the version now *running*,
    // so the next tick does not weigh a box against a stale one.
    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    let authority = InMemoryOtaState::new();
    let cloud = FakeCloudSync::new();

    installer.apply(b"#!/bin/sh\nexit 0\n").expect("apply");
    installer.commit().expect("commit");
    let standing = installer.begin_boot().expect("boot");
    assert_eq!(standing, BootStanding::Unconfirmed { attempt: 1 });

    confirm_boot(&cloud, &authority, &installer, store(), standing).await;

    assert!(
        !root.path().join("bin").join("unconfirmed").exists(),
        "the marker is cleared, so ordinary restarts never accumulate towards a revert"
    );
    let recorded = authority
        .last_self_test(store())
        .await
        .expect("read")
        .expect("a verdict is on record");
    assert_eq!(recorded.version, pos_edge::released().expect("parses"));
    assert!(recorded.passed);
}

#[tokio::test]
async fn a_box_with_no_update_layout_still_reports_which_binary_it_runs() {
    // Production-readiness R1. The boot report used to be spawned inside the update loop, so a box
    // with no `bin/current` reported nothing at all — and the fleet view held NULL for exactly the
    // boxes an upgrade campaign has to find and lay out by hand. `confirm_boot`'s own contract says
    // the report is sent in every case; `NoUpdateLayout` is what lets the wiring honour it.
    let cloud = RecordingCloud::default();
    let authority = InMemoryOtaState::new();

    confirm_boot(
        &cloud,
        &authority,
        &NoUpdateLayout,
        store(),
        BootStanding::Settled,
    )
    .await;

    let sent = cloud.reports();
    assert_eq!(sent.len(), 1, "a store with no update layout still reports");
    assert_eq!(sent[0].store, store());
    assert_eq!(
        sent[0].installed,
        pos_edge::tag(),
        "and the report names the binary it is actually running"
    );
    assert_eq!(
        authority.last_self_test(store()).await.expect("read"),
        None,
        "reporting records no verdict of its own — nothing installed here"
    );
}

#[tokio::test]
async fn an_ordinary_restart_does_not_overwrite_a_recorded_failure() {
    // A store that failed a release keeps that fact until the next install replaces it. Recording a
    // pass earned by no install would erase the one thing the console knows about that store.
    let authority = InMemoryOtaState::new();
    let failed = SelfTest {
        version: ReleaseVersion::new(9, 9, 9),
        passed: false,
    };
    authority
        .record_self_test(store(), failed)
        .await
        .expect("record");

    let root = TempDir::new().expect("temp dir");
    let installer = laid_out(root.path());
    confirm_boot(
        &FakeCloudSync::new(),
        &authority,
        &installer,
        store(),
        BootStanding::Settled,
    )
    .await;

    assert_eq!(
        authority.last_self_test(store()).await.expect("read"),
        Some(failed),
        "a settled boot reports, and records nothing"
    );
}
