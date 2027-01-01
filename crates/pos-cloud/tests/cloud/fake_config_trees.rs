// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory configuration trees, the empty one the relay's tests use, and what a test seeds or
//! reads in them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::config_tree::{
    CapabilityValidator, ConfigLevel, ConfigStoreError, ConfigTree, ConfigTreeState,
    ConfigTreeStore, TreeHead,
};
use pos_cloud::fleet::PrintAgentStanding;
use pos_cloud::lease::{
    Region, RegionAcknowledgement, RegionAcknowledgementError, RegionAcknowledgementStore,
    RegionWrite,
};
use pos_cloud::version::{UpdateOutcome, Version, Versioned};
use pos_proto::enums::EdgePlacement;
use pos_proto::ids::{ConfigVersionId, EventId, StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

use crate::{config_poll, sync};

/// A recorded liveness contact: the version the store reported holding (or `None`) and the contact
/// instant in Unix ms — mirroring the `store_liveness` row's `(config_version_held, last_seen_at)`.
pub(crate) type RecordedSeen = (Option<ConfigVersionId>, i64);

/// Every store's tree state, each carrying the version this fake last wrote it at — the `state` and
/// `xmin` columns of one `config_trees` row.
pub(crate) type ConfigRows = HashMap<(TenantId, StoreId), Versioned<ConfigTreeState>>;

/// When each store's handover was retired and by whom — `store_lease.retired_at`/`retired_by`.
/// Named because the two columns are written and cleared together and mean
/// nothing apart: a schema in which one can exist without the other is one that will hold exactly
/// that.
pub(crate) type Retirements = HashMap<(TenantId, StoreId), (i64, String)>;

/// The print-agent standings a store last reported, keyed as `store_liveness` is (ADR-0112).
pub(crate) type RecordedAgents = HashMap<(TenantId, StoreId), Vec<PrintAgentStanding>>;

/// The tills' last reads one heartbeat reported (B7.3).
pub(crate) type DeviceReads = Vec<pos_cloud::config_tree::DeviceReadBeat>;

/// Up to when a store said it had sent everything, and the last event of it (ADR-0385).
pub(crate) type SentUntil = (Timestamp, Option<EventId>);

/// The config-tree store, keyed by `(tenant, store)` exactly as the real table. `seen` mirrors the
/// `store_liveness` upsert so a test can assert the config pull recorded the store's contact.
#[derive(Clone, Default)]
pub(crate) struct FakeConfigTrees {
    pub(crate) rows: Arc<Mutex<ConfigRows>>,
    seen: Arc<Mutex<HashMap<(TenantId, StoreId), RecordedSeen>>>,
    /// The publish backlog a heartbeat last reported, mirroring `store_liveness.outbox_depth`. A
    /// heartbeat that reported none leaves the entry alone, as the adapter's `COALESCE` does.
    outbox: Arc<Mutex<HashMap<(TenantId, StoreId), u64>>>,
    /// The print-agent standings a heartbeat last reported, mirroring `store_liveness.print_agents`
    /// ([ADR-0112](../../../docs/adr/0112-print-agents.md)). Same `COALESCE` rule as the depth, and
    /// the case that matters is the one it does *not* share: an empty list is a report, so it
    /// replaces the entry rather than leaving it — a manager releasing the last terminal must not
    /// leave a stale agent on the console.
    print_agents: Arc<Mutex<RecordedAgents>>,
    /// The package a heartbeat last reported (ADR-0189).
    pub(crate) packages:
        Arc<Mutex<HashMap<(TenantId, StoreId), pos_cloud::config_tree::PackageBeat>>>,
    pub(crate) config_wakes:
        Arc<Mutex<HashMap<(TenantId, StoreId), pos_cloud::config_tree::ConfigWakeBeat>>>,
    /// The tills' last reads a heartbeat reported (B7.3).
    pub(crate) device_reads: Arc<Mutex<HashMap<(TenantId, StoreId), DeviceReads>>>,
    /// Up to when the store last said it had sent everything, and its last event (ADR-0385).
    pub(crate) all_sent: Arc<Mutex<HashMap<(TenantId, StoreId), SentUntil>>>,
    /// The disk reading a heartbeat last reported (ADR-0284).
    pub(crate) disks: Arc<Mutex<HashMap<(TenantId, StoreId), pos_cloud::config_tree::DiskBeat>>>,
    /// The country report a heartbeat last made (ADR-0390).
    pub(crate) countries:
        Arc<Mutex<HashMap<(TenantId, StoreId), pos_cloud::config_tree::CountryBeat>>>,
    /// The store-LAN device counts a heartbeat last reported (ADR-0281).
    pub(crate) store_lan:
        Arc<Mutex<HashMap<(TenantId, StoreId), pos_cloud::config_tree::StoreLanBeat>>>,
    /// A store's recorded answer to its region difference, mirroring
    /// `store_region_acknowledgement` ([ADR-0114](../../../docs/adr/0114-region-is-required-recorded-visible.md)).
    /// One row per store and overwritten, exactly as the table is.
    acknowledgements: Arc<Mutex<HashMap<(TenantId, StoreId), RegionAcknowledgement>>>,
    /// The authoritative lease generation per store, mirroring `store_lease` (ADR-0108). Absent
    /// until the first bump, which is what "no lease in force" means.
    leases: Arc<Mutex<HashMap<(TenantId, StoreId), u64>>>,
    /// The edge placement per store, mirroring the `store_lease.edge_placement` column
    /// (ADR-0110). Keyed and written only by [`LeaseStore::bump`], exactly as the
    /// column is, so a test cannot set it by a route that does not exist.
    placements: Arc<Mutex<HashMap<(TenantId, StoreId), EdgePlacement>>>,
    /// The generation the last bump displaced and nothing has proved drained, mirroring the
    /// `store_lease.superseded_generation` column (ADR-0110). Written by
    /// the same `bump` call as the two maps above, under the same lock section, for the reason the
    /// placement's own note gives: a fake that updated them separately would pass tests the real
    /// column — one row, one statement — could not.
    superseded: Arc<Mutex<HashMap<(TenantId, StoreId), u64>>>,
    /// When a handover was retired and by whom, mirroring `store_lease.retired_at`/`retired_by`
    /// (ADR-0110). Written under the same lock section as the three maps above for
    /// the same reason, and — like the real statement — **cleared by every bump**: a new handover
    /// has a new outgoing machine, so a retirement from the previous one no longer describes
    /// anything.
    retired: Arc<Mutex<Retirements>>,
    /// Where each store's hosted machine is, mirroring the `store_lease.region_country` and
    /// `region_label` columns (ADR-0114). Absent is the honest state for an
    /// in-store placement: the machine is in the shop and has no region.
    ///
    /// One map holding the pair rather than two maps holding a half each, because the real
    /// statement writes and clears both columns together and there is no write anywhere that
    /// touches one alone — a fake with two maps would let a test produce a row the schema's writes
    /// cannot.
    regions: Arc<Mutex<HashMap<(TenantId, StoreId), Region>>>,
    next_version: Arc<Mutex<u64>>,
    /// A competing publish to land *between* the next read and its write, so a test can produce the
    /// race the retry exists for. `(key, value)` is set on the Store layer, as another node publish
    /// would set it.
    pub(crate) interpose: Arc<Mutex<Option<(String, serde_json::Value)>>>,
    /// The highest receipt number the fake's log holds for any store (ADR-0149), or `None` for a
    /// log with no settled bill.
    pub(crate) highest_receipt: Arc<Mutex<Option<u64>>>,
}

impl pos_cloud::lease::LeaseStore for FakeConfigTrees {
    async fn highest_receipt_number(
        &self,
        _tenant: TenantId,
        _store: StoreId,
    ) -> Result<Option<u64>, pos_cloud::lease::LeaseStoreError> {
        Ok(*self.highest_receipt.lock().expect("lock"))
    }

    /// Bumps in memory exactly as the adapter's one statement does: absent starts at generation 0,
    /// present moves to `generation + 1`, and there is no way to set an arbitrary value.
    ///
    /// The placement follows the same `COALESCE` the SQL does — a bump that names one sets it, a
    /// bump that names none keeps what is there, and a store's first bump with none falls to the
    /// column's `IN_STORE` default. Both maps are written under the same call, which is the property
    /// ADR-0110 is about; a fake that updated them separately would pass tests the real column
    /// could not.
    async fn bump(
        &self,
        tenant: TenantId,
        store: StoreId,
        _issued_at: Timestamp,
        edge_placement: Option<EdgePlacement>,
        region: RegionWrite,
        acknowledge_undrained: Option<pos_core::lease::LeaseGeneration>,
        expected_generation: Option<pos_core::lease::LeaseGeneration>,
    ) -> Result<pos_cloud::lease::LeaseBumpOutcome, pos_cloud::lease::LeaseStoreError> {
        let mut leases = self.leases.lock().expect("lock");
        let mut placements = self.placements.lock().expect("lock");
        let mut superseded = self.superseded.lock().expect("lock");
        let mut retired = self.retired.lock().expect("lock");
        let mut regions = self.regions.lock().expect("lock");
        let held = leases.get(&(tenant, store)).copied();
        // The two conditions the real statement evaluates in its own `WHERE`, in the same order and
        // for the same reason: a caller holding a stale read is told *that*, rather than being sent
        // to acknowledge a handover it has not seen. Checked before anything is written, because in
        // the adapter the check and the write are one statement.
        if held.map(pos_core::lease::LeaseGeneration::new) != expected_generation {
            return Ok(pos_cloud::lease::LeaseBumpOutcome::VersionMismatch {
                current: held.map(pos_core::lease::LeaseGeneration::new),
            });
        }
        if let Some(undrained) = superseded.get(&(tenant, store)).copied()
            && acknowledge_undrained != Some(pos_core::lease::LeaseGeneration::new(undrained))
        {
            return Ok(pos_cloud::lease::LeaseBumpOutcome::Undrained {
                superseded: pos_core::lease::LeaseGeneration::new(undrained),
            });
        }
        let next = held.map_or(0, |value| value.saturating_add(1));
        leases.insert((tenant, store), next);
        // The generation just displaced, mirroring `superseded_generation = store_lease.generation`
        // in the real upsert: the value *before* the increment, and absent for a first-ever lease,
        // which supersedes nobody. Read from `held` rather than recomputed from `next`, so a change
        // to how `next` is derived cannot silently make the two disagree.
        if let Some(previous) = held {
            superseded.insert((tenant, store), previous);
        }
        // `retired_at = NULL, retired_by = NULL` in the same SET clause. A bump starts a new
        // handover, so the previous one's retirement stops describing this row.
        retired.remove(&(tenant, store));
        let placement = edge_placement.unwrap_or_else(|| {
            placements
                .get(&(tenant, store))
                .copied()
                .unwrap_or(EdgePlacement::InStore)
        });
        placements.insert((tenant, store), placement);
        // The `CASE WHEN $7` the statement uses: `Keep` leaves both columns exactly as they are,
        // and the other two decide them. Written under the same lock section as the placement it
        // qualifies, because in the adapter they are one statement — a fake that wrote them
        // separately would pass tests the real row could not.
        match region {
            RegionWrite::Keep => {}
            RegionWrite::Clear => {
                regions.remove(&(tenant, store));
            }
            RegionWrite::Set(region) => {
                regions.insert((tenant, store), region);
            }
        }
        Ok(pos_cloud::lease::LeaseBumpOutcome::Issued(
            pos_cloud::lease::LeaseBump {
                generation: pos_core::lease::LeaseGeneration::new(next),
                edge_placement: placement,
                // Read back out of the map rather than echoed from the argument, as the adapter
                // reads it out of `RETURNING`: a swap in place reports the region the store has.
                region: regions.get(&(tenant, store)).cloned(),
                superseded_generation: superseded
                    .get(&(tenant, store))
                    .copied()
                    .map(pos_core::lease::LeaseGeneration::new),
            },
        ))
    }

    async fn current(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<pos_core::lease::LeaseGeneration>, pos_cloud::lease::LeaseStoreError> {
        Ok(self
            .leases
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .copied()
            .map(pos_core::lease::LeaseGeneration::new))
    }

    /// The adapter's `UPDATE … WHERE superseded_generation = $3`: clears only when the column holds
    /// the named value, and reports what it holds instead when it does not.
    async fn settle_handover(
        &self,
        tenant: TenantId,
        store: StoreId,
        superseded: pos_core::lease::LeaseGeneration,
    ) -> Result<pos_cloud::lease::SettleOutcome, pos_cloud::lease::LeaseStoreError> {
        let leases = self.leases.lock().expect("lock");
        let mut in_flight = self.superseded.lock().expect("lock");
        if !leases.contains_key(&(tenant, store)) {
            return Ok(pos_cloud::lease::SettleOutcome::NoLease);
        }
        let current = in_flight.get(&(tenant, store)).copied();
        if current != Some(superseded.value()) {
            return Ok(pos_cloud::lease::SettleOutcome::NotSuperseded {
                current: current.map(pos_core::lease::LeaseGeneration::new),
            });
        }
        in_flight.remove(&(tenant, store));
        Ok(pos_cloud::lease::SettleOutcome::Settled)
    }

    /// The adapter's `UPDATE … WHERE generation > 0 AND superseded_generation IS NULL AND
    /// retired_at IS NULL`: every precondition checked before anything is written, in the
    /// statement's own order, so a person looking at an in-flight handover is told *that* rather
    /// than being told it is already retired.
    async fn retire(
        &self,
        tenant: TenantId,
        store: StoreId,
        retired_at: Timestamp,
        retired_by: &str,
    ) -> Result<pos_cloud::lease::RetireOutcome, pos_cloud::lease::LeaseStoreError> {
        let leases = self.leases.lock().expect("lock");
        let in_flight = self.superseded.lock().expect("lock");
        let mut retired = self.retired.lock().expect("lock");
        let Some(generation) = leases.get(&(tenant, store)).copied() else {
            return Ok(pos_cloud::lease::RetireOutcome::NoLease);
        };
        if let Some(superseded) = in_flight.get(&(tenant, store)).copied() {
            return Ok(pos_cloud::lease::RetireOutcome::Undrained {
                superseded: pos_core::lease::LeaseGeneration::new(superseded),
            });
        }
        if let Some((at, by)) = retired.get(&(tenant, store)).cloned() {
            return Ok(pos_cloud::lease::RetireOutcome::AlreadyRetired {
                at: Timestamp::from_milliseconds_since_epoch(at).expect("a stored instant"),
                by,
            });
        }
        // Generation 0 is the store's first lease and supersedes nobody, so there is no previous
        // machine to call unnecessary — the same fact the fleet read reports as no handover state.
        if generation == 0 {
            return Ok(pos_cloud::lease::RetireOutcome::NeverSuperseded);
        }
        retired.insert(
            (tenant, store),
            (
                retired_at.as_milliseconds_since_epoch(),
                retired_by.to_owned(),
            ),
        );
        Ok(pos_cloud::lease::RetireOutcome::Retired)
    }
}

impl FakeConfigTrees {
    /// The `(held_version, seen_at_ms)` last recorded for a store, or `None` if it never checked in.
    pub(crate) fn recorded_seen(&self, tenant: TenantId, store: StoreId) -> Option<RecordedSeen> {
        self.seen
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .copied()
    }

    /// The publish backlog a heartbeat last reported for a store, or `None` if none ever did.
    pub(crate) fn recorded_outbox_depth(&self, tenant: TenantId, store: StoreId) -> Option<u64> {
        self.outbox
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .copied()
    }

    /// The print-agent standings a heartbeat last reported, or `None` if none ever did.
    pub(crate) fn recorded_print_agents(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Option<Vec<PrintAgentStanding>> {
        self.print_agents
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .cloned()
    }
}

impl FakeConfigTrees {
    /// The next row version, as the adapter's `xmin::text` is: a token, not a number a caller may
    /// reason about (ADR-0095).
    pub(crate) fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }

    /// Puts a store-layer document in the tree, as a publish would, so a read has something to
    /// find. Only the Store layer is written, which is where the console's node publishes write.
    pub(crate) fn seed_store_layer(
        &self,
        tenant: TenantId,
        store: StoreId,
        layer: serde_json::Value,
    ) {
        let version = self.mint();
        let state = ConfigTreeState {
            layers: [
                serde_json::json!({}),
                serde_json::json!({}),
                layer,
                serde_json::json!({}),
            ],
            history: Vec::new(),
            k: 8,
        };
        self.rows
            .lock()
            .expect("lock")
            .insert((tenant, store), Versioned::new(state, version));
    }
}

impl RegionAcknowledgementStore for FakeConfigTrees {
    /// Overwrites, as the adapter's `ON CONFLICT … DO UPDATE` does — a fake that appended would
    /// pass tests the real table could not.
    async fn record(
        &self,
        tenant: TenantId,
        store: StoreId,
        acknowledgement: &RegionAcknowledgement,
    ) -> Result<(), RegionAcknowledgementError> {
        self.acknowledgements
            .lock()
            .expect("lock")
            .insert((tenant, store), acknowledgement.clone());
        Ok(())
    }

    async fn current(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<RegionAcknowledgement>, RegionAcknowledgementError> {
        Ok(self
            .acknowledgements
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .cloned())
    }
}

impl ConfigTreeStore for FakeConfigTrees {
    async fn head(&self, t: TenantId, s: StoreId) -> Result<Option<TreeHead>, ConfigStoreError> {
        Ok(config_poll::head(&self.rows, t, s))
    }

    async fn load(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError> {
        let handed_out = self
            .rows
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .cloned();

        // Land the competing publish now, after this caller has its (already stale) read. Its save
        // will find the version moved — which is precisely the interleave a node publish must
        // survive without troubling anyone.
        if let Some((key, value)) = self.interpose.lock().expect("lock").take() {
            let version = self.mint();
            let mut rows = self.rows.lock().expect("lock");
            let mut state = rows.get(&(tenant, store)).map_or_else(
                || ConfigTreeState {
                    layers: [
                        serde_json::json!({}),
                        serde_json::json!({}),
                        serde_json::json!({}),
                        serde_json::json!({}),
                    ],
                    history: Vec::new(),
                    k: 8,
                },
                |row| row.record.clone(),
            );
            if let serde_json::Value::Object(map) = &mut state.layers[2] {
                map.insert(key, value);
            }
            rows.insert((tenant, store), Versioned::new(state, version));
        }
        Ok(handed_out)
    }

    async fn save(
        &self,
        tenant: TenantId,
        store: StoreId,
        state: &ConfigTreeState,
        expected: Option<&Version>,
    ) -> Result<UpdateOutcome, ConfigStoreError> {
        let version = self.mint();
        let mut rows = self.rows.lock().expect("lock");
        // The same four answers `store-postgres` gives, so a test that passes here is not passing on
        // a laxer store: a first publish must actually be first, a version-gated one needs a row to
        // gate on, and the version it names must still be the stored one.
        let refusal = match (rows.get(&(tenant, store)), expected) {
            (None, None) => None,
            (None, Some(_)) => Some(UpdateOutcome::NotFound),
            (Some(_), None) => Some(UpdateOutcome::VersionMismatch),
            (Some(existing), Some(expected)) => {
                (&existing.etag != expected).then_some(UpdateOutcome::VersionMismatch)
            }
        };
        if let Some(refusal) = refusal {
            return Ok(refusal);
        }
        rows.insert(
            (tenant, store),
            Versioned::new(state.clone(), version.clone()),
        );
        Ok(UpdateOutcome::Updated(version))
    }

    async fn record_store_seen(
        &self,
        tenant: TenantId,
        store: StoreId,
        held_version: Option<ConfigVersionId>,
        seen_at: Timestamp,
    ) -> Result<(), ConfigStoreError> {
        self.seen.lock().expect("lock").insert(
            (tenant, store),
            (held_version, seen_at.as_milliseconds_since_epoch()),
        );
        Ok(())
    }

    async fn record_package_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        _seen_at: Timestamp,
        beat: &pos_cloud::config_tree::PackageBeat,
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(&self.packages, (tenant, store), beat)
    }

    async fn record_config_wake_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        _seen_at: Timestamp,
        beat: &pos_cloud::config_tree::ConfigWakeBeat,
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(&self.config_wakes, (tenant, store), beat)
    }

    async fn record_device_reads_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        _seen_at: Timestamp,
        reads: &[pos_cloud::config_tree::DeviceReadBeat],
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(&self.device_reads, (tenant, store), &reads.to_vec())
    }

    async fn record_all_sent(
        &self,
        tenant: TenantId,
        store: StoreId,
        sent_until: Timestamp,
        last_event_id: Option<EventId>,
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(
            &self.all_sent,
            (tenant, store),
            &(sent_until, last_event_id),
        )
    }

    async fn record_disk_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        _seen_at: Timestamp,
        beat: &pos_cloud::config_tree::DiskBeat,
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(&self.disks, (tenant, store), beat)
    }

    async fn record_country_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        _seen_at: Timestamp,
        beat: &pos_cloud::config_tree::CountryBeat,
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(&self.countries, (tenant, store), beat)
    }

    async fn country_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<pos_cloud::config_tree::CountryBeat>, ConfigStoreError> {
        let countries = self.countries.lock().expect("lock");
        Ok(countries.get(&(tenant, store)).cloned())
    }

    async fn record_store_lan_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        _seen_at: Timestamp,
        beat: &pos_cloud::config_tree::StoreLanBeat,
    ) -> Result<(), ConfigStoreError> {
        sync::record_beat(&self.store_lan, (tenant, store), beat)
    }

    async fn record_store_heartbeat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        outbox_depth: Option<u64>,
        _lease_generation: Option<u64>,
        print_agents: Option<Vec<PrintAgentStanding>>,
    ) -> Result<(), ConfigStoreError> {
        // A heartbeat advances last_seen only, keeping any held version a prior pull recorded.
        self.seen
            .lock()
            .expect("lock")
            .entry((tenant, store))
            .and_modify(|entry| entry.1 = seen_at.as_milliseconds_since_epoch())
            .or_insert((None, seen_at.as_milliseconds_since_epoch()));
        // A depth the store did not report leaves the last one it did alone — the adapter's
        // `COALESCE`, so a test that passes here is not passing on a laxer store.
        if let Some(depth) = outbox_depth {
            self.outbox
                .lock()
                .expect("lock")
                .insert((tenant, store), depth);
        }
        if let Some(agents) = print_agents {
            self.print_agents
                .lock()
                .expect("lock")
                .insert((tenant, store), agents);
        }
        Ok(())
    }
}

/// Gives `store` a tree whose history publishes each document on the Store layer in turn, at the
/// instant beside it, as a run of console publishes would. Each version's id is minted at its
/// instant, which is what a rollback reads to tell a version from before the switch.
pub(crate) fn seed_versions(
    trees: &FakeConfigTrees,
    tenant_id: TenantId,
    store: StoreId,
    versions: &[(i64, serde_json::Value)],
) {
    let mut tree = ConfigTree::new(store, CapabilityValidator);
    for (n, (at_ms, document)) in (1_u128..).zip(versions) {
        let at = u64::try_from(*at_ms).expect("an instant after the epoch");
        tree.publish(
            ConfigLevel::Store,
            document.clone(),
            ConfigVersionId::new(Ulid::from_parts(at, n)),
            Vec::new(),
        )
        .expect("a document the validator accepts");
    }
    let version = trees.mint();
    trees
        .rows
        .lock()
        .expect("lock")
        .insert((tenant_id, store), Versioned::new(tree.state(), version));
}

/// The document a store runs: its newest version's, which its edge holds and the guest intake reads.
pub(crate) fn running_document(
    trees: &FakeConfigTrees,
    tenant_id: TenantId,
    store: StoreId,
) -> serde_json::Value {
    trees
        .rows
        .lock()
        .expect("lock")
        .get(&(tenant_id, store))
        .and_then(|row| {
            row.record
                .history
                .last()
                .map(|version| version.effective.clone())
        })
        .unwrap_or(serde_json::Value::Null)
}

/// How many versions a store's tree holds.
pub(crate) fn version_count(trees: &FakeConfigTrees, tenant_id: TenantId, store: StoreId) -> usize {
    trees
        .rows
        .lock()
        .expect("lock")
        .get(&(tenant_id, store))
        .map_or(0, |row| row.record.history.len())
}

/// A config-tree store that has published nothing, so the relay falls back to its defaults (intake
/// enabled, the default park). Enough to exercise the queue and the pull/ack path.
#[derive(Clone)]
pub(crate) struct EmptyConfigTrees;

impl ConfigTreeStore for EmptyConfigTrees {
    async fn load(
        &self,
        _tenant: TenantId,
        _store: StoreId,
    ) -> Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError> {
        Ok(None)
    }

    async fn save(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _state: &ConfigTreeState,
        _expected: Option<&Version>,
    ) -> Result<UpdateOutcome, ConfigStoreError> {
        Ok(UpdateOutcome::Updated(Version::new("1")))
    }

    async fn record_store_seen(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _held_version: Option<ConfigVersionId>,
        _seen_at: Timestamp,
    ) -> Result<(), ConfigStoreError> {
        Ok(())
    }

    async fn record_store_heartbeat(
        &self,
        _tenant: TenantId,
        _store: StoreId,
        _seen_at: Timestamp,
        _outbox_depth: Option<u64>,
        _lease_generation: Option<u64>,
        _print_agents: Option<Vec<PrintAgentStanding>>,
    ) -> Result<(), ConfigStoreError> {
        Ok(())
    }
}
