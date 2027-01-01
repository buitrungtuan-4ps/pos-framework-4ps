// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The seam that persists a store's [`ConfigTree`](super::ConfigTree) state
//! ([ADR-0033](../../../../docs/adr/0033-config-tree.md)).
//!
//! The engine ([`super::tree`]) is pure and holds a store's tree in memory; this is where that tree
//! is loaded from and saved to durable storage. A [`ConfigTreeState`] — the
//! four authored layers plus the published history — is what crosses the seam, so the whole tree
//! round-trips through one JSON document per `(tenant, store)`, keyed and RLS-isolated by tenant
//! exactly as the rollup read model is. A table in `store-postgres`; a fake in tests.

use core::future::Future;
use std::collections::BTreeMap;

use pos_proto::ids::{ConfigVersionId, EventId, StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::time::Timestamp;

use super::{ConfigTreeState, PublishedVersion};
use crate::version::{UpdateOutcome, Version, Versioned};

/// One bound print agent, as the store last reported it
/// ([ADR-0112](../../../docs/adr/0112-print-agents.md)).
///
/// Ids are kept as raw strings for the reason the config versions below are: the cloud did not mint
/// the paired device id — the store did — and one report the cloud cannot parse must not fail a
/// whole fleet read. The console shows what the store said.
///
/// Carries no personal data by construction: two opaque identifiers and a duration. Nothing a ticket
/// *says* helps diagnose a stalled agent, so nothing a ticket says is here.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct PrintAgentStanding {
    /// The terminal a console admin created and a manager bound at the till.
    pub agent_device_id: String,
    /// The paired device answering for it.
    pub paired_device_id: String,
    /// How long the oldest still-unacknowledged job has waited, or `None` when nothing is waiting.
    ///
    /// `None` is the healthy answer and is deliberately not zero: an agent with an empty queue and
    /// one whose ticket arrived this instant are different states, and only one is about to become
    /// an alert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_unacknowledged_secs: Option<u64>,
}

/// Persists and loads a store's config-tree state, keyed by `(tenant, store)`. `Sync`, because one
/// handle serves every request at once.
pub trait ConfigTreeStore: Sync {
    /// Loads a store's tree state with the [`Version`] it was read at, or `None` if it has never
    /// been published to.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store itself could not be read (not for an absent tree, which is
    /// `Ok(None)`).
    fn load(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> impl Future<Output = Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError>> + Send;

    /// The store's current version, without reading any document
    /// ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
    /// decision 4): `None` when the store has no tree, and a [`TreeHead`] whose `version` is `None`
    /// when it has one with nothing published yet.
    ///
    /// The store poll asks this first and answers `up_to_date` from it alone when the store already
    /// holds that version, which is almost every poll. The default reads it from [`Self::load`]; a
    /// store that keeps the head apart from the history answers from the head alone.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store could not be read.
    fn head(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> impl Future<Output = Result<Option<TreeHead>, ConfigStoreError>> + Send
    where
        Self: Sync,
    {
        async move {
            Ok(self.load(tenant, store).await?.map(|tree| TreeHead {
                version: tree.record.history.last().map(|version| version.id),
            }))
        }
    }

    /// What a store poll needs when the store is behind (ADR-0306 decision 4): the tree with a
    /// history holding the current version and, when it is within *K* of current, the version the
    /// store holds, so [`ConfigTree::update_for`](super::ConfigTree::update_for) sends a delta from
    /// it, or a snapshot when it is absent. The default is [`Self::load`], whose history holds both
    /// whenever the store keeps them.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store could not be read.
    fn load_for_sync(
        &self,
        tenant: TenantId,
        store: StoreId,
        held: Option<ConfigVersionId>,
    ) -> impl Future<Output = Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError>> + Send
    where
        Self: Sync,
    {
        let _ = held;
        self.load(tenant, store)
    }

    /// Every version the store still keeps that a person published, and the current one, oldest first — the
    /// console's version list (ADR-0069 G2, ADR-0368 decision 3) — or `None` when the store has no tree.
    ///
    /// [`Self::load`] returns only the newest versions a delta can be computed from (ADR-0306
    /// decision 3); this is the whole retained history.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store could not be read.
    fn version_ids(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> impl Future<Output = Result<Option<Vec<ConfigVersionId>>, ConfigStoreError>> + Send
    where
        Self: Sync,
    {
        async move {
            Ok(self.load(tenant, store).await?.map(|tree| {
                let history = &tree.record.history;
                let last = history.last().map(|version| version.id);
                history
                    .iter()
                    .filter(|version| !version.automatic || Some(version.id) == last)
                    .map(|version| version.id)
                    .collect()
            }))
        }
    }

    /// One retained version, with its effective document: what the console compares and what a
    /// rollback restores (ADR-0306 decision 5).
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store could not be read.
    fn version(
        &self,
        tenant: TenantId,
        store: StoreId,
        version_id: ConfigVersionId,
    ) -> impl Future<Output = Result<VersionLookup, ConfigStoreError>> + Send
    where
        Self: Sync,
    {
        async move {
            Ok(match self.load(tenant, store).await? {
                None => VersionLookup::NoTree,
                Some(tree) => tree
                    .record
                    .history
                    .into_iter()
                    .find(|version| version.id == version_id)
                    .map_or(VersionLookup::Missing, VersionLookup::Found),
            })
        }
    }

    /// Each node a retained version named, with the newest version that named it — the console's
    /// "which node is stale" read (finding F6) — or `None` when the store has no tree.
    ///
    /// A version that names no node is silence, not absence ([`PublishedVersion::nodes`]), so it
    /// moves no node's date. The default walks [`Self::load`]'s history.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store could not be read.
    fn node_versions(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> impl Future<Output = Result<Option<BTreeMap<String, ConfigVersionId>>, ConfigStoreError>> + Send
    where
        Self: Sync,
    {
        async move {
            Ok(self.load(tenant, store).await?.map(|tree| {
                let mut dated = BTreeMap::new();
                for version in &tree.record.history {
                    for node in &version.nodes {
                        dated.insert(node.clone(), version.id);
                    }
                }
                dated
            }))
        }
    }

    /// Persists a store's tree state, replacing the prior one **only if it is still at `expected`**
    /// ([ADR-0095](../../../../docs/adr/0095-conditional-writes-for-collections.md)).
    ///
    /// `expected` is `None` for a store that has no row yet: the write must then *create* one, and
    /// is refused as [`UpdateOutcome::VersionMismatch`] if another publish created it first. That
    /// case is expressible here — unlike for the keyed upserts ADR-0095 defers — because "no row"
    /// and "a row at some version" are distinguishable states of one document.
    ///
    /// # Why this is the check that matters
    ///
    /// A handler also compares the caller's `If-Match` against the `ConfigVersionId` it loaded, and
    /// that comparison is what lets a refusal *name* the version an operator was editing. But it is
    /// checked against a read that may already be stale: two publishes can both load at `v1`, both
    /// find the caller's token matches, and both save. **A check against your own stale read is not
    /// a check.** This precondition is evaluated by the store at write time, and it is what actually
    /// prevents the interleave.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the store could not be written.
    fn save(
        &self,
        tenant: TenantId,
        store: StoreId,
        state: &ConfigTreeState,
        expected: Option<&Version>,
    ) -> impl Future<Output = Result<UpdateOutcome, ConfigStoreError>> + Send;

    /// Records that a store contacted the cloud on its config pull
    /// ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md)): the contact instant `seen_at` and the
    /// config version it reported holding (`None` if it holds nothing yet). This is the fleet-liveness
    /// read model's only write; the config pull is the liveness signal, so the seam that owns
    /// config-pull persistence records it. Callers treat it as best-effort telemetry and must not fail
    /// the pull the store needs if this write fails.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_store_seen(
        &self,
        tenant: TenantId,
        store: StoreId,
        held_version: Option<ConfigVersionId>,
        seen_at: Timestamp,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send;

    /// Records a store's lightweight heartbeat ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md)
    /// slice 2): advances `last_seen_at` to `seen_at`, and records `outbox_depth` when the store
    /// reported one, for a store that is up but not currently pulling config (a parked long-poll, or
    /// a quiet period between publishes). It leaves the recorded held version and last-config-pull
    /// instant untouched — a heartbeat is "I am here", not "I pulled". Unlike the config-pull capture
    /// this is the request's whole purpose, so the caller surfaces a failure rather than swallowing
    /// it.
    ///
    /// `outbox_depth` is how many events the store has committed and not yet published
    /// ([`EventStore::outbox_depth`](pos_ports::event_store::EventStore::outbox_depth)) — the store's
    /// own backlog, the opposite direction from the relay backlog the fleet row already carries.
    /// `None` means the store did not say (an older edge, or one whose log could not be read), which
    /// is not the same answer as zero and must leave whatever was last recorded alone.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_store_heartbeat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        outbox_depth: Option<u64>,
        lease_generation: Option<u64>,
        print_agents: Option<Vec<PrintAgentStanding>>,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send;

    /// Records what a heartbeat said about the store's package
    /// ([ADR-0189](../../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 6):
    /// the version it runs and the configuration it last refused for its package, replacing what was
    /// recorded. A heartbeat that said nothing about it is not passed here.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_package_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &PackageBeat,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, seen_at, beat);
        async { Ok(()) }
    }

    /// Records what a heartbeat said about how configuration reaches the store and how fast
    /// ([ADR-0195](../../../../docs/adr/0195-the-cloud-wakes-a-store-to-pull-its-config.md)), replacing
    /// what was recorded. A heartbeat that said nothing about it is not passed here.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_config_wake_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &ConfigWakeBeat,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, seen_at, beat);
        async { Ok(()) }
    }

    /// Records which package version each of the store's paired tills last read, as a heartbeat
    /// said (roadmap-v3 B7.3), replacing what was recorded. A heartbeat that said nothing about its
    /// tills is not passed here.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_device_reads_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        reads: &[DeviceReadBeat],
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, seen_at, reads);
        async { Ok(()) }
    }

    /// Records which countries the store's release carries and which one it holds, as a heartbeat said
    /// (ADR-0390), replacing what was recorded. A heartbeat that said nothing about it is not passed here.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_country_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &CountryBeat,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, seen_at, beat);
        async { Ok(()) }
    }

    /// What the store's last heartbeat said about its country, or `None` where none did: a new store, or a
    /// release older than the report. The default knows nothing.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be read.
    fn country_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> impl Future<Output = Result<Option<CountryBeat>, ConfigStoreError>> + Send {
        let _ = (tenant, store);
        async { Ok(None) }
    }

    /// Records the room left on the store's database volume, as a heartbeat said (ADR-0284),
    /// replacing what was recorded. A heartbeat that said nothing about its disk is not passed here.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_disk_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &DiskBeat,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, seen_at, beat);
        async { Ok(()) }
    }

    /// Records that by `sent_until` the store had sent everything it had committed, `last_event_id` the last
    /// of it (ADR-0385 decision 4). Changes nothing where the cloud does not hold that event, or knows of a
    /// later instant.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_all_sent(
        &self,
        tenant: TenantId,
        store: StoreId,
        sent_until: Timestamp,
        last_event_id: Option<EventId>,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, sent_until, last_event_id);
        async { Ok(()) }
    }

    /// Records how many paired devices use HTTP and HTTPS, as a heartbeat said (ADR-0281),
    /// replacing what was recorded. A heartbeat that said nothing about them is not passed here.
    ///
    /// The default records nothing, for a store that keeps no fleet row.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if the liveness row could not be written.
    fn record_store_lan_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &StoreLanBeat,
    ) -> impl Future<Output = Result<(), ConfigStoreError>> + Send {
        let _ = (tenant, store, seen_at, beat);
        async { Ok(()) }
    }

    /// The country each of `stores` has published in its `locale` node, for the stores that name
    /// one ([ADR-0318](../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
    /// decision 3); a store with no tree or no country is left out.
    ///
    /// The default loads each tree ([`countries_by_loading`]). A store backed by a database reads
    /// the current layers alone, in one query, rather than every tree's history.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if a tree could not be read.
    fn published_countries(
        &self,
        tenant: TenantId,
        stores: &[StoreId],
    ) -> impl Future<Output = Result<Vec<(StoreId, CountryCode)>, ConfigStoreError>> + Send {
        countries_by_loading(self, tenant, stores)
    }

    /// What each of `stores` runs at `node`'s `field`, `None` where it runs none; a store with no tree is
    /// left out. How many stores a new number lowers is counted from it (ADR-0374 decision 3).
    ///
    /// The default loads each tree. A store backed by a database reads the current layers alone, in one
    /// query.
    ///
    /// # Errors
    ///
    /// [`ConfigStoreError`] if a tree could not be read.
    fn running_field(
        &self,
        tenant: TenantId,
        stores: &[StoreId],
        (node, field): (&str, &str),
    ) -> impl Future<Output = Result<Vec<(StoreId, Option<serde_json::Value>)>, ConfigStoreError>> + Send
    {
        async move {
            let mut running = Vec::with_capacity(stores.len());
            for store in stores {
                if let Some(tree) = self.load(tenant, *store).await? {
                    running.push((*store, field_of(&tree.record.effective(), node, field)));
                }
            }
            Ok(running)
        }
    }
}

/// The value a composed document holds at `node`'s `field`.
#[must_use]
pub fn field_of(
    document: &serde_json::Value,
    node: &str,
    field: &str,
) -> Option<serde_json::Value> {
    document.get(node)?.get(field).cloned()
}

/// [`ConfigTreeStore::published_countries`] by loading each store's tree in turn: right for a fake,
/// and for a store with few trees.
///
/// # Errors
///
/// [`ConfigStoreError`] if a tree could not be read.
pub async fn countries_by_loading<S: ConfigTreeStore + ?Sized>(
    trees: &S,
    tenant: TenantId,
    stores: &[StoreId],
) -> Result<Vec<(StoreId, CountryCode)>, ConfigStoreError> {
    let mut countries = Vec::with_capacity(stores.len());
    for store in stores {
        let tree = trees.load(tenant, *store).await?;
        if let Some(country) = tree.and_then(|tree| tree.record.published_country()) {
            countries.push((*store, country));
        }
    }
    Ok(countries)
}

/// A store's current configuration version, as [`ConfigTreeStore::head`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeHead {
    /// The version the store should run, or `None` when its tree has published nothing yet.
    pub version: Option<ConfigVersionId>,
}

/// What [`ConfigTreeStore::version`] found.
#[derive(Clone, Debug, PartialEq)]
pub enum VersionLookup {
    /// The store has no tree: nothing was ever published to it.
    NoTree,
    /// The store has a tree, and keeps no version with that id: never published, or no longer
    /// kept (ADR-0306 decision 6).
    Missing,
    /// The version, with its effective document.
    Found(PublishedVersion),
}

/// What one heartbeat said about the store LAN
/// ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
/// decision 5): how many paired devices last used HTTP, and HTTPS. Counts only, never a device.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
pub struct StoreLanBeat {
    /// Devices that last reached the store server over HTTP.
    pub http: u32,
    /// Devices that last reached it over HTTPS.
    pub https: u32,
}

impl StoreLanBeat {
    /// The most devices one store reports: far more than any shop pairs, and what the column holds.
    pub const DEVICES_MAX: u32 = 100_000;

    /// Whether the beat is one an edge could have sent.
    #[must_use]
    pub const fn is_bounded(&self) -> bool {
        self.http <= Self::DEVICES_MAX && self.https <= Self::DEVICES_MAX
    }
}

/// What one heartbeat said about the store's country
/// ([ADR-0390](../../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)
/// decision 3): the one published for the store as its server holds it, and those its release carries.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
pub struct CountryBeat {
    /// The published country, ISO 3166-1 alpha-2, or `null` where the store holds none.
    pub published: Option<String>,
    /// The countries the store's release has rules for.
    pub carried: Vec<String>,
}

impl CountryBeat {
    /// More countries than there are.
    const CARRIED_MAX: usize = 300;

    /// Whether the beat is one an edge could have sent: country codes, and no more than there are.
    #[must_use]
    pub fn is_bounded(&self) -> bool {
        self.carried.len() <= Self::CARRIED_MAX
            && self
                .carried
                .iter()
                .chain(&self.published)
                .all(|code| CountryCode::parse(code).is_ok())
    }

    /// Whether the store's release has rules for `country`.
    #[must_use]
    pub fn carries(&self, country: &str) -> bool {
        self.carried.iter().any(|code| code == country)
    }

    /// The published country the release has no rules for, or `None` where it has them or none is published.
    #[must_use]
    pub fn not_carried(&self) -> Option<&str> {
        self.published
            .as_deref()
            .filter(|country| !self.carries(country))
    }
}

/// A store saying that it had nothing left to send
/// ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
/// decision 4).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
pub struct AllSentBeat {
    /// How long ago at most it looked, in milliseconds, by the store server's own running clock and with
    /// the longest its request may take added.
    pub age_ms: u64,
    /// The last event it had committed, a ULID; absent for a store that has committed none, and in a batch
    /// of events, whose last event it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>)]
    pub last_event_id: Option<EventId>,
}

impl AllSentBeat {
    /// The instant the beat speaks of, by the cloud's clock, which reads `now`.
    #[must_use]
    pub fn sent_until(&self, now: Timestamp) -> Option<Timestamp> {
        let age = i64::try_from(self.age_ms).ok()?;
        let at = now.as_milliseconds_since_epoch().checked_sub(age)?;
        Timestamp::from_milliseconds_since_epoch(at).ok()
    }
}

/// What one heartbeat said about the volume holding the store's database
/// ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)):
/// two numbers, and nothing that names a path.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
pub struct DiskBeat {
    /// Bytes the store server may still write.
    pub free_bytes: u64,
    /// The volume's size, in bytes.
    pub total_bytes: u64,
}

impl DiskBeat {
    /// Whether the beat is one an edge could have sent: a volume with a size, and no more free than
    /// that size, within what the database column holds.
    #[must_use]
    pub fn is_bounded(&self) -> bool {
        let fits = |bytes: u64| i64::try_from(bytes).is_ok();
        self.total_bytes > 0 && self.free_bytes <= self.total_bytes && fits(self.total_bytes)
    }
}

/// What one heartbeat said about one paired till (B7.3): the package version it last read from the
/// edge, and when. A device id names a device, never a person.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
pub struct DeviceReadBeat {
    /// The till, a ULID.
    pub device_id: String,
    /// The package version it was served, or `null` for its release's default package.
    #[schema(required = true)]
    pub package_version_id: Option<String>,
    /// When it read it, in Unix milliseconds on the store's clock.
    pub read_at_ms: i64,
}

impl DeviceReadBeat {
    /// The most tills one heartbeat reports, as the edge holds at most that many.
    pub const DEVICES_MAX: usize = 64;

    /// The longest id a beat keeps, in characters.
    pub const TEXT_MAX: usize = 64;

    /// Whether `reads` is a report an edge could have sent: at most [`Self::DEVICES_MAX`] tills,
    /// each named once, with ids no longer than an id.
    #[must_use]
    pub fn are_bounded(reads: &[Self]) -> bool {
        let short = |text: &str| text.chars().count() <= Self::TEXT_MAX;
        let mut ids: Vec<&str> = reads.iter().map(|read| read.device_id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        reads.len() <= Self::DEVICES_MAX
            && ids.len() == reads.len()
            && reads.iter().all(|read| {
                short(&read.device_id) && read.package_version_id.as_deref().is_none_or(short)
            })
    }
}

/// What one heartbeat said about config delivery (ADR-0195): whether the store hears the cloud's
/// wake or runs on the poll alone, and the time from wake to apply over its latest wakes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
pub struct ConfigWakeBeat {
    /// `CONFIG_DELIVERY_WAKE`, or `CONFIG_DELIVERY_POLL` for a store on the poll alone.
    pub delivery: String,
    /// How many wake-to-apply times the figures are drawn from; the edge keeps its latest 128.
    pub samples: u32,
    /// Their 95th percentile, in milliseconds; absent with no samples.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub p95_ms: Option<u64>,
    /// The longest of them, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub max_ms: Option<u64>,
}

impl ConfigWakeBeat {
    /// The longest delivery name a beat keeps, in characters.
    pub const TEXT_MAX: usize = 64;

    /// The most samples a beat may say it drew from.
    pub const SAMPLES_MAX: u32 = 1024;

    /// Whether the beat is one an edge could have sent.
    #[must_use]
    pub fn is_bounded(&self) -> bool {
        self.delivery.chars().count() <= Self::TEXT_MAX && self.samples <= Self::SAMPLES_MAX
    }
}

/// What one heartbeat said about the store's package.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
pub struct PackageBeat {
    /// The package version the store runs, or absent for its release's default package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub package_version_id: Option<String>,
    /// The configuration the store last refused for its package, while the latest one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub refused: Option<RefusedBeat>,
}

/// A configuration a store refused for its package; it kept the one before.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
pub struct RefusedBeat {
    /// The configuration version refused.
    pub config_version_id: String,
    /// The package version it carried, when the store could read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub package_version_id: Option<String>,
    /// `PACKAGE_MALFORMED`, `PACKAGE_INVALID` or `EDGE_TOO_OLD`.
    pub reason: String,
}

impl PackageBeat {
    /// The longest id or reason a beat keeps, in characters; longer text is not one this cloud wrote.
    pub const TEXT_MAX: usize = 64;

    /// Whether every text the beat carries is within [`Self::TEXT_MAX`].
    #[must_use]
    pub fn is_bounded(&self) -> bool {
        let fits = |text: &str| text.chars().count() <= Self::TEXT_MAX;
        self.package_version_id.as_deref().is_none_or(fits)
            && self.refused.as_ref().is_none_or(|refused| {
                fits(&refused.config_version_id)
                    && fits(&refused.reason)
                    && refused.package_version_id.as_deref().is_none_or(fits)
            })
    }
}

/// A failure of the config-tree store itself — the database is unreachable, or a stored document
/// could not be decoded. Distinct from a validation refusal ([`ConfigError`](super::ConfigError)),
/// which is a verdict on an authored change rather than a storage fault.
#[derive(Debug, thiserror::Error)]
#[error("the config-tree store failed: {0}")]
pub struct ConfigStoreError(String);

impl ConfigStoreError {
    /// A store failure carrying a human-readable reason (for the server's log).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

#[cfg(test)]
mod tests {
    //! The history reads' defaults, over a store that keeps the whole history in its state, as an
    //! in-memory store does.

    use std::collections::BTreeMap;

    use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;
    use serde_json::json;

    use super::{ConfigStoreError, ConfigTreeStore, TreeHead, VersionLookup};
    use crate::config_tree::{ConfigTreeState, DEFAULT_K, PublishedVersion};
    use crate::version::{UpdateOutcome, Version, Versioned};

    /// One tree, or none, held as it was built.
    struct Held(Option<ConfigTreeState>);

    impl ConfigTreeStore for Held {
        async fn load(
            &self,
            _tenant: TenantId,
            _store: StoreId,
        ) -> Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError> {
            Ok(self
                .0
                .clone()
                .map(|state| Versioned::new(state, Version::new("1"))))
        }

        async fn save(
            &self,
            _tenant: TenantId,
            _store: StoreId,
            _state: &ConfigTreeState,
            _expected: Option<&Version>,
        ) -> Result<UpdateOutcome, ConfigStoreError> {
            Ok(UpdateOutcome::NotFound)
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
            _print_agents: Option<Vec<super::PrintAgentStanding>>,
        ) -> Result<(), ConfigStoreError> {
            Ok(())
        }
    }

    fn version(n: u128) -> ConfigVersionId {
        ConfigVersionId::new(Ulid::from_u128(n))
    }

    fn ids() -> (TenantId, StoreId) {
        (
            TenantId::new(Ulid::from_u128(1)),
            StoreId::new(Ulid::from_u128(2)),
        )
    }

    fn published(n: u128, nodes: &[&str]) -> PublishedVersion {
        PublishedVersion {
            id: version(n),
            effective: json!({ "n": n }),
            nodes: nodes.iter().map(|node| (*node).to_owned()).collect(),
            automatic: false,
        }
    }

    fn tree(history: Vec<PublishedVersion>) -> Held {
        Held(Some(ConfigTreeState {
            layers: std::array::from_fn(|_| json!({})),
            history,
            k: DEFAULT_K,
        }))
    }

    #[tokio::test]
    async fn the_head_is_the_newest_version_and_none_before_the_first_publish() {
        let (tenant, store) = ids();
        let held = tree(vec![published(1, &[]), published(2, &[])]);
        assert_eq!(
            held.head(tenant, store).await.expect("reads"),
            Some(TreeHead {
                version: Some(version(2))
            })
        );
        assert_eq!(
            tree(Vec::new()).head(tenant, store).await.expect("reads"),
            Some(TreeHead { version: None }),
            "a tree with nothing published has a head with no version"
        );
        assert_eq!(Held(None).head(tenant, store).await.expect("reads"), None);
    }

    #[tokio::test]
    async fn the_version_list_is_oldest_first_and_one_version_is_found_or_missing() {
        let (tenant, store) = ids();
        let held = tree(vec![published(1, &[]), published(2, &[])]);
        assert_eq!(
            held.version_ids(tenant, store).await.expect("reads"),
            Some(vec![version(1), version(2)])
        );
        assert_eq!(
            held.version(tenant, store, version(1))
                .await
                .expect("reads"),
            VersionLookup::Found(published(1, &[]))
        );
        assert_eq!(
            held.version(tenant, store, version(9))
                .await
                .expect("reads"),
            VersionLookup::Missing
        );
        assert_eq!(
            Held(None)
                .version(tenant, store, version(1))
                .await
                .expect("reads"),
            VersionLookup::NoTree
        );
    }

    #[tokio::test]
    async fn a_node_is_dated_by_the_newest_version_naming_it_and_silence_moves_nothing() {
        let (tenant, store) = ids();
        let held = tree(vec![
            published(1, &["menu", "tax"]),
            published(2, &["tax"]),
            published(3, &[]),
        ]);
        let dated = held
            .node_versions(tenant, store)
            .await
            .expect("reads")
            .expect("a tree");
        assert_eq!(
            dated,
            BTreeMap::from([
                ("menu".to_owned(), version(1)),
                ("tax".to_owned(), version(2)),
            ])
        );
    }
}
