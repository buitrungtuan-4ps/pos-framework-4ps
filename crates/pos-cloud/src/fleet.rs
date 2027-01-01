// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The fleet read model seam ([ADR-0068](../../../docs/adr/0068-fleet-liveness.md) slice 3).
//!
//! The console's operational answer to "is the fleet up, and is it in sync?" reads four facts about
//! each store together — its identity and status (the [registry](crate::registry)), its liveness
//! (`store_liveness`, captured on every config pull and heartbeat), its config drift (the version it
//! holds vs the one currently published), its relay backlog (unreported orders queued for its POS),
//! and its own publish backlog (events committed at the store and not yet shipped, as of its last
//! heartbeat). None of those is a new write; this seam only *reads* them, joined per tenant.
//!
//! Online/offline is deliberately **not** a stored fact — a store never announces it went quiet — so
//! it is derived at read time by the caller from `now − last_seen_at` against a freshness threshold
//! the HTTP layer owns. This seam therefore returns the raw `last_seen_at`, not a boolean, so the
//! threshold stays one decision in one place. A trait so it runs against an in-memory fake in tests
//! and a `store-postgres` join in the cloud (the impl lives in [`crate::persistence`], the SQL in
//! `store-postgres`).

use core::future::Future;

use crate::lease::{Region, StorePlacement};
use pos_cloud_api::paged::{ListFilter, SortField};
use pos_cloud_api::paging::{Page, PageRequest};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use store_postgres::FleetOrder;

use crate::registry::EntityStatus;

// Moved to pos-cloud-config with the config-tree store whose heartbeat records it (ADR-0170
// decision 4); re-exported so `crate::fleet::PrintAgentStanding` still names it.
pub use crate::config_tree::PrintAgentStanding;

/// One store's fleet row: identity and status, liveness, config drift, and relay backlog. Every
/// liveness/backlog field is optional because a store may be registered but never yet seen,
/// un-configured (nothing published), or have an empty queue.
///
/// The config versions are kept as raw strings, not parsed [`ConfigVersionId`](pos_proto::ids::ConfigVersionId)s:
/// the *published* version is one the cloud minted (always well-formed), but the *held* version is
/// whatever the edge last reported, and a malformed report must not fail the whole fleet read — the
/// console shows it verbatim and flags the drift.
#[derive(Debug, Clone)]
pub struct FleetRow {
    /// The store id.
    pub store_id: StoreId,
    /// The human name.
    pub name: String,
    /// Active or archived (the registry status).
    pub status: EntityStatus,
    /// The store's most recent contact (a config pull or a heartbeat), or `None` if it has never
    /// checked in. The caller derives online/offline from this against its freshness threshold.
    pub last_seen_at: Option<Timestamp>,
    /// The store's most recent *config pull* specifically, or `None` — distinct from `last_seen_at`,
    /// which a bare heartbeat also advances.
    pub last_config_pull_at: Option<Timestamp>,
    /// The config version the store reported holding on its last pull, or `None`.
    pub config_version_held: Option<String>,
    /// The store's currently-published config version, or `None` if nothing has been published to it.
    pub config_version_published: Option<String>,
    /// How many orders are queued for the store's POS and not yet reported.
    pub relay_backlog: u64,
    /// When the oldest still-pending queued order arrived, or `None` if the queue is empty.
    pub relay_oldest_pending_at: Option<Timestamp>,
    /// The binary version the store last reported running ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md)),
    /// or `None` if it has never reported. A raw string for the same reason the held config version is:
    /// it is whatever the edge last said.
    pub installed_version: Option<String>,
    /// Whether the store's last post-install self-test passed, or `None` if it has never reported.
    pub self_test_ok: Option<bool>,
    /// When the store last reported an update outcome, or `None`.
    pub reported_at: Option<Timestamp>,
    /// How many events the store has committed and not yet published, as of its last heartbeat, or
    /// `None` if it has never reported one (an older edge, or one whose log could not be read).
    ///
    /// The store's *own* backlog, and the mirror image of [`relay_backlog`](Self::relay_backlog):
    /// that one counts orders the cloud is holding *for* the store, this one counts sales the store
    /// is holding *from* the cloud. `None` is deliberately not zero — "did not say" and "nothing
    /// pending" are different answers, and a console that showed both as `0` would report a silent
    /// store as caught up.
    pub outbox_depth: Option<u64>,
    /// When the store reported [`outbox_depth`](Self::outbox_depth), or `None`. A depth is only as
    /// current as the heartbeat that carried it, so the instant travels with it.
    pub outbox_reported_at: Option<Timestamp>,
    /// The lease generation the box last reported holding
    /// ([ADR-0108](../../../docs/adr/0108-the-lease-generation-is-authority.md)), or `None` if it
    /// has never said — an older edge, or one whose lease row could not be read.
    ///
    /// Read together with [`lease_generation_authoritative`](Self::lease_generation_authoritative):
    /// the *pair* is what makes a **split** legible. Either number alone leaves a replaced machine
    /// looking exactly like a quiet one.
    pub lease_generation_held: Option<u64>,
    /// When the store reported it, or `None`. Travels with the generation for the same reason the
    /// outbox instant does.
    pub lease_reported_at: Option<Timestamp>,
    /// The store's **authoritative** lease generation, or `None` if the cloud has never issued this
    /// store one — every store until an operator deliberately does, which reads as "no lease in
    /// force" and never as generation `0`.
    pub lease_generation_authoritative: Option<u64>,
    /// Where the machine holding that generation runs
    /// ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    ///
    /// Three-valued rather than `Option<EdgePlacement>`, because a fleet reader must tell a store
    /// nobody has bumped from a store whose stored token this binary cannot read — see
    /// [`StorePlacement`]. The alert engine reads this same row, and those two absences carry
    /// opposite severities.
    pub edge_placement: StorePlacement,
    /// Where in the world that machine is, or `None`
    /// ([ADR-0114](../../../docs/adr/0114-region-is-required-recorded-visible.md)).
    ///
    /// Deliberately a plain `Option` rather than a three-valued type like [`StorePlacement`] beside
    /// it. That distinction exists because "no lease row" and "a token this binary cannot read"
    /// carry *opposite* severities for a quiet store, and a reader that collapsed them would page
    /// one level too low. A region has no such asymmetry: nothing scores urgency by it, nothing
    /// routes by it here, and every way of not having one — never bumped, in-store, a row no
    /// bump has given one — means the same thing to every reader: there is nothing to show.
    pub region: Option<Region>,
    /// The print-agent standings the store last reported, or `None` if it never has — an older edge,
    /// or one whose record could not be read ([ADR-0112](../../../docs/adr/0112-print-agents.md)).
    ///
    /// An empty list is *not* `None`: it is the store saying it has no bound agent, which a manager
    /// releasing the last terminal produces and which the console must render as "none" rather than
    /// as the stale list it held before.
    pub print_agents: Option<Vec<PrintAgentStanding>>,
    /// When the store reported them, or `None`. Travels with the list for the same reason the outbox
    /// instant travels with the depth: a standing is only as current as the beat that carried it.
    pub print_agents_reported_at: Option<Timestamp>,
    /// The generation the last bump displaced and nothing has yet proved drained, or `None`
    /// ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    ///
    /// While this is `Some`, a machine somewhere may still hold events this cloud has never seen —
    /// so a handover is in flight no matter how healthy the *new* machine looks. `None` means no
    /// machine owes anything, which covers a store that never had a handover as well as one whose
    /// handover finished.
    pub superseded_generation: Option<u64>,
    /// When a person decided this handover's outgoing machine is no longer needed, or `None`
    /// ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    ///
    /// Nothing transitions into this on its own and nothing ever will: it is a judgement about money
    /// and risk that no fact in this system implies. It describes the *current* handover, because a
    /// bump clears it alongside the `superseded_generation` it replaces.
    pub retired_at: Option<Timestamp>,
    /// The deciding admin's id, or `None`. An id rather than an email, deliberately — the audit
    /// trail holds the address as it stood, and this row is read by anyone who can open the fleet
    /// console.
    pub retired_by: Option<String>,
    /// What the store's heartbeat last said about its package, and when
    /// ([ADR-0189](../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 6), or
    /// `None` if no heartbeat ever has: an older edge.
    pub package: Option<ReportedPackage>,
    /// What the store's heartbeat last said about config delivery, and when
    /// ([ADR-0195](../../../docs/adr/0195-the-cloud-wakes-a-store-to-pull-its-config.md)), or `None`
    /// if no heartbeat ever has: an older edge.
    pub config_wake: Option<ReportedConfigWake>,
    /// Which package version each paired till last read, and when the heartbeat said so (roadmap-v3
    /// B7.3), or `None` if no heartbeat ever has: an older edge.
    pub devices: Option<ReportedDevices>,
    /// The room left on the store's database volume, and when the heartbeat said so (ADR-0284), or
    /// `None` if no heartbeat ever has: an older edge, or one whose reading failed.
    pub disk: Option<ReportedDisk>,
    /// The country published for the store as its server holds it, and those its release carries (ADR-0390), or
    /// `None` if no heartbeat ever said so: an older edge.
    pub country: Option<crate::config_tree::CountryBeat>,
}

/// The room left on a store's database volume as its heartbeat reported it (ADR-0284).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportedDisk {
    /// Bytes free and the volume's size.
    pub beat: crate::config_tree::DiskBeat,
    /// When the heartbeat said so.
    pub reported_at: Timestamp,
}

impl ReportedDisk {
    /// The reading as the liveness row stores it, or `None` when no heartbeat
    /// reported one, or a stored value cannot be read.
    #[must_use]
    pub fn from_row(row: &store_postgres::FleetStoreRow) -> Option<Self> {
        let reported_at =
            Timestamp::from_milliseconds_since_epoch(row.disk_reported_at_ms?).ok()?;
        let bytes = |value: Option<i64>| value.and_then(|value| u64::try_from(value).ok());
        Some(Self {
            beat: crate::config_tree::DiskBeat {
                free_bytes: bytes(row.disk_free_bytes)?,
                total_bytes: bytes(row.disk_total_bytes)?,
            },
            reported_at,
        })
    }
}

/// The tills' last reads as a store's heartbeat reported them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedDevices {
    /// Each till's last read.
    pub reads: Vec<crate::config_tree::DeviceReadBeat>,
    /// When the heartbeat said so.
    pub reported_at: Timestamp,
}

impl ReportedDevices {
    /// The reads as the liveness row stores them, or `None` when no heartbeat
    /// reported them, or the instant or the stored array cannot be read.
    #[must_use]
    pub fn from_row(row: &store_postgres::FleetStoreRow) -> Option<Self> {
        let reported_at =
            Timestamp::from_milliseconds_since_epoch(row.device_reads_reported_at_ms?).ok()?;
        let reads = serde_json::from_str(row.device_reads_json.as_deref()?).ok()?;
        Some(Self { reads, reported_at })
    }
}

/// A store's config delivery as its heartbeat reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedConfigWake {
    /// Wake or poll, and the wake-to-apply times.
    pub beat: crate::config_tree::ConfigWakeBeat,
    /// When the heartbeat said so.
    pub reported_at: Timestamp,
}

impl ReportedConfigWake {
    /// The report as the liveness row stores it, or `None` when no heartbeat
    /// reported one or its instant cannot be read.
    #[must_use]
    pub fn from_row(row: &store_postgres::FleetStoreRow) -> Option<Self> {
        let reported_at =
            Timestamp::from_milliseconds_since_epoch(row.config_wake_reported_at_ms?).ok()?;
        let non_negative = |ms: Option<i64>| ms.and_then(|ms| u64::try_from(ms).ok());
        Some(Self {
            beat: crate::config_tree::ConfigWakeBeat {
                delivery: row.config_delivery.clone()?,
                samples: row
                    .config_wake_samples
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
                p95_ms: non_negative(row.config_wake_p95_ms),
                max_ms: non_negative(row.config_wake_max_ms),
            },
            reported_at,
        })
    }
}

/// A store's package as its heartbeat reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedPackage {
    /// The version it runs and the configuration it last refused.
    pub beat: crate::config_tree::PackageBeat,
    /// When the heartbeat said so.
    pub reported_at: Timestamp,
}

impl ReportedPackage {
    /// The package as the liveness row stores it, or `None` when no heartbeat
    /// reported one or its instant cannot be read. It borrows the row, so the fleet mapping reads
    /// it before moving the row's other fields out.
    #[must_use]
    pub fn from_row(row: &store_postgres::FleetStoreRow) -> Option<Self> {
        let reported_at =
            Timestamp::from_milliseconds_since_epoch(row.package_reported_at_ms?).ok()?;
        let refused = row
            .package_refused_config_version_id
            .clone()
            .zip(row.package_refusal_reason.clone())
            .map(
                |(config_version_id, reason)| crate::config_tree::RefusedBeat {
                    config_version_id,
                    package_version_id: row.package_refused_version_id.clone(),
                    reason,
                },
            );
        Some(Self {
            beat: crate::config_tree::PackageBeat {
                package_version_id: row.package_version_id.clone(),
                refused,
            },
            reported_at,
        })
    }
}

/// The orders a page of the fleet comes in, each putting the stores that need somebody first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FleetSort(pub FleetOrder);

impl SortField for FleetSort {
    const TOKENS: &'static [(&'static str, Self)] = &[
        ("newest", Self(FleetOrder::Newest)),
        ("name", Self(FleetOrder::Name)),
        ("last_seen", Self(FleetOrder::LastSeen)),
        ("config", Self(FleetOrder::Config)),
        ("backlog", Self(FleetOrder::Backlog)),
        ("outbox", Self(FleetOrder::Outbox)),
        ("delivery", Self(FleetOrder::Delivery)),
        ("package", Self(FleetOrder::Package)),
        ("disk", Self(FleetOrder::Disk)),
        ("installed", Self(FleetOrder::Installed)),
        ("self_test", Self(FleetOrder::SelfTest)),
        ("reported", Self(FleetOrder::Reported)),
    ];
}

/// Reads the fleet read model, per tenant.
pub trait FleetStore {
    /// Every store's fleet row for a tenant, newest store first.
    ///
    /// # Errors
    ///
    /// [`FleetStoreError`] if the underlying store could not be read.
    fn list_fleet(
        &self,
        tenant: TenantId,
    ) -> impl Future<Output = Result<Vec<FleetRow>, FleetStoreError>> + Send;

    /// The release each of a tenant's stores last reported; a store that has reported none is left out.
    /// The default reads it from the whole fleet.
    ///
    /// # Errors
    ///
    /// [`FleetStoreError`] if the underlying store could not be read.
    fn reported_releases(
        &self,
        tenant: TenantId,
    ) -> impl Future<Output = Result<Vec<(StoreId, String)>, FleetStoreError>> + Send
    where
        Self: Sync,
    {
        async move {
            let fleet = self.list_fleet(tenant).await?.into_iter();
            Ok(fleet
                .filter_map(|row| Some((row.store_id, row.installed_version?)))
                .collect())
        }
    }

    /// One page of a tenant's fleet whose store name holds the search, with how many matched
    /// (ADR-0098).
    ///
    /// # Errors
    ///
    /// [`FleetStoreError`] if the underlying store could not be read.
    fn list_fleet_page(
        &self,
        tenant: TenantId,
        page: PageRequest,
        filter: &ListFilter<FleetSort>,
    ) -> impl Future<Output = Result<Page<FleetRow>, FleetStoreError>> + Send;

    /// One store's fleet row within its tenant, or `None` if the tenant has no such store.
    ///
    /// # Errors
    ///
    /// [`FleetStoreError`] if the underlying store could not be read.
    fn store_detail(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> impl Future<Output = Result<Option<FleetRow>, FleetStoreError>> + Send;
}

/// Records a store's OTA report onto the liveness read model ([ADR-0078](../../../docs/adr/0078-sync-and-ota-closure.md)):
/// the version it is now running and whether its self-test passed. A report is also a liveness contact,
/// so it advances the store's `last_seen_at`. The only *write* to the fleet read model besides the
/// config-pull/heartbeat liveness capture; a trait so it runs against a fake in tests and a
/// `store-postgres` upsert in the cloud.
pub trait OtaReportStore {
    /// Records that `store` (in `tenant`) is now running `installed` and whether its self-test
    /// passed, at `reported_at`.
    ///
    /// `self_test_passed` is `None` for a store that has never self-tested, which writes SQL `NULL`
    /// into a column that was always nullable — so [`FleetStore::self_test_ok`]'s `None` becomes
    /// reachable for the case the console already renders it as (ADR-0078 Amendment 1).
    ///
    /// # Errors
    ///
    /// [`FleetStoreError`] if the liveness row could not be written.
    fn record_report(
        &self,
        tenant: TenantId,
        store: StoreId,
        installed: &str,
        self_test_passed: Option<bool>,
        reported_at: Timestamp,
    ) -> impl Future<Output = Result<(), FleetStoreError>> + Send;
}

/// The release each store last reported, read from the fleet read model: what the settings publish
/// asks before it compiles a package version into a store's document
/// ([ADR-0189](../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 5).
#[derive(Clone, Debug)]
pub struct FleetReleases<F>(pub F);

impl<F: FleetStore + Sync> pos_cloud_config::package_pin::StoreReleases for FleetReleases<F> {
    async fn installed_release(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
    ) -> Result<Option<String>, String> {
        self.0
            .store_detail(tenant_id, store_id)
            .await
            .map(|row| row.and_then(|row| row.installed_version))
            .map_err(|error| error.to_string())
    }
}

/// A failure of the fleet read model itself — one of the joined tables could not be read, a stored
/// value could not be decoded, or a report could not be written.
#[derive(Debug, thiserror::Error)]
#[error("the fleet store failed: {0}")]
pub struct FleetStoreError(String);

impl FleetStoreError {
    /// Wraps a message (for the server's log).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}
