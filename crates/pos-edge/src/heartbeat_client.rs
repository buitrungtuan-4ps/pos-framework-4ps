// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge liveness heartbeat loop ([ADR-0068](../../../docs/adr/0068-fleet-liveness.md) slice 2).
//!
//! A store's config-pull loop ([`config_client`](crate::config_client)) already tells the cloud the
//! store is alive on every pull, but a store that is up and simply not pulling — a parked long-poll,
//! a quiet period between publishes — would otherwise fall silent and read as offline. This is the
//! lightweight ping that keeps `last_seen_at` fresh regardless: a background loop that POSTs the
//! store's heartbeat on a fixed interval.
//!
//! The HTTP is a seam ([`HeartbeatTransport`]), so the loop is tested with no socket, exactly as the
//! config-pull loop is; the field implementation is an HTTPS `POST /sync/stores/{id}/heartbeat`
//! authenticated with the store's scoped API key. A missed heartbeat is never fatal — the store keeps
//! trading locally — so a transport error is logged and the next tick simply retries.
//!
//! # The ping carries the store's own backlog
//!
//! A heartbeat is the one rail that reaches the cloud on a fixed interval whether or not the store
//! has anything else to say, so it is where the store reports how far behind its event publishing
//! is ([`EventStore::outbox_depth`]). Without it the cloud can see how many orders it is holding
//! *for* a store and nothing at all about how many sales the store is holding *from* it — a box
//! whose NATS link has been down for a day looks identical to one that is perfectly current. The
//! depth is a count, never an event body, so it carries no personal data (`docs/pos-spec.md` §13).
//!
//! # …and the lease generation it holds
//!
//! For the same reason, the ping is where the store says which lease generation it holds
//! ([ADR-0108](../../../docs/adr/0108-the-lease-generation-is-authority.md)). The cloud knows the
//! *authoritative* generation — it issued it — but until the box reports its own, a **split** is
//! invisible: a store that has been replaced and a store that has simply not pulled config yet look
//! identical from the console. Reporting it is what turns "this box refuses to update" into
//! "this box holds 3, the store is on 4", which is the difference between a mystery and a diagnosis.
//! A generation is a counter, not a person, so it carries no personal data either.
//!
//! # …and which terminals have a print agent, and whether anything is stuck behind one
//!
//! For a store whose edge is not in the shop, printing goes through an agent on a terminal
//! ([ADR-0112](../../../docs/adr/0112-print-agents.md)), and that agent is the one moving part with
//! **no other rail to the cloud at all**: it talks to the edge over the shop LAN and to nothing else.
//! Silence behind it is reported to the till immediately — the settle answers
//! `PRINT_AGENT_UNAVAILABLE` while the guest is still standing there — but an operator watching a
//! fleet would otherwise learn about it from a phone call the next morning.
//!
//! So the ping carries one standing per binding: which terminal, which paired device answers for it,
//! and how long its oldest unacknowledged job has waited. Two opaque ids and a duration. Nothing a
//! ticket *says* helps diagnose a stalled agent, so nothing a ticket says is sent.

use core::future::Future;
use core::num::NonZeroU32;
use core::time::Duration;
use std::sync::Arc;

use crate::store_lan::devices::DeviceTransports;
use pos_edge_app::store::EdgeStore;

use pos_core::lease::LeaseGeneration;
use pos_ports::event_store::LogPosition;
use pos_proto::ClockSource as _;
use pos_proto::ids::{DeviceId, EventId};
use pos_proto::ulid::Ulid;

use crate::app::{ConfigWakeReport, DeviceRead, Edge, RefusedPackage};
use crate::clock::SystemClock;
use crate::lease_state::LeaseAuthority;
use crate::print_agent::{AgentBacklog, PrintAgents};

/// A failure of the heartbeat transport itself — the cloud is unreachable or refused the ping.
#[derive(Debug, thiserror::Error)]
#[error("the heartbeat transport failed: {0}")]
pub struct HeartbeatError(String);

impl HeartbeatError {
    /// Wraps a reason (for the store's log — a heartbeat carries no personal data).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// What one heartbeat says about the store beyond "I am here".
///
/// Every field is optional and the whole report may be empty, because the cloud's route is older
/// than the report: a store that cannot answer a question says nothing about it rather than
/// guessing, and the cloud leaves whatever it last recorded alone.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HeartbeatReport {
    /// How many events the store has committed and not yet published, or `None` if its log could not
    /// be read. Deliberately not "0 on failure": zero is the good answer, and reporting it for a
    /// store whose log is unreadable would report the healthiest possible state for the least
    /// healthy one.
    pub outbox_depth: Option<u64>,
    /// The lease generation this box holds, or `None` if it has never taken one — a store the cloud
    /// has never issued a lease to, which is every store until an operator does
    /// ([ADR-0108](../../../docs/adr/0108-the-lease-generation-is-authority.md)).
    ///
    /// `None` is also what an unreadable authority reports, for the same reason the depth does not
    /// report `0`: the cloud must not be told a generation the box did not actually say.
    pub lease_generation: Option<u64>,
    /// One standing per bound print agent ([ADR-0112](../../../docs/adr/0112-print-agents.md)), or
    /// `None` if this box did not look.
    ///
    /// Three states, and the middle one is the reason it is an `Option` around a list rather than a
    /// bare list. `None` is *did not ask* — an older edge, or one whose record could not be read;
    /// the cloud leaves whatever it last knew alone. `Some(empty)` is *asked, and there are none*,
    /// which a manager revoking the last binding produces and which the cloud must record, because
    /// leaving a revoked agent standing on the console is exactly the stale answer this field exists
    /// to prevent. The same distinction `outbox_depth` draws between `None` and `0`.
    pub print_agents: Option<Vec<PrintAgentStanding>>,
    /// The package version the store runs and the last document refused for its package
    /// ([ADR-0189](../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 6), or
    /// `None` if this source did not look.
    pub package: Option<PackageReport>,
    /// How configuration reaches the store and how fast
    /// ([ADR-0195](../../../docs/adr/0195-the-cloud-wakes-a-store-to-pull-its-config.md)), or `None`
    /// if this source did not look.
    pub config_wake: Option<ConfigWakeReport>,
    /// Which package version each paired till last read and when (roadmap-v3 B7.3), or `None` if
    /// this source did not look. `Some(empty)` is a store none of whose tills has read since it
    /// started.
    pub devices: Option<Vec<DeviceRead>>,
    /// The room left on the volume holding the store's database
    /// ([ADR-0284](../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)),
    /// or `None` if this source did not look or the reading failed.
    pub disk: Option<crate::disk::DiskSpace>,
    /// How many paired devices last used HTTP and HTTPS (ADR-0281), or `None` if not looked at.
    pub store_lan_devices: Option<(u32, u32)>,
    /// When the store found nothing waiting to be sent, or `None` if something was or it did not look.
    pub all_sent: Option<AllSent>,
}

/// The store looked, and had nothing left to send
/// ([ADR-0385](../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
/// decision 4). Everything it had committed by `looked` is acknowledged, `last_event_id` the last of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllSent {
    /// When it began to look, by the running clock no one can set.
    pub looked: tokio::time::Instant,
    /// The last event it had committed, or `None` for a store that has committed none.
    pub last_event_id: Option<EventId>,
}

impl AllSent {
    /// The heartbeat body's `all_sent` field. The age counts the longest the request may take on its way, so
    /// the cloud never reads it as younger than it is.
    fn to_json(self) -> serde_json::Value {
        let age = self.looked.elapsed() + cloud_sync_http::REQUEST_TIMEOUT;
        let age_ms = u64::try_from(age.as_millis()).unwrap_or(u64::MAX);
        match self.last_event_id {
            Some(id) => serde_json::json!({ "age_ms": age_ms, "last_event_id": id.to_string() }),
            None => serde_json::json!({ "age_ms": age_ms }),
        }
    }
}

/// Adds a report's `config_wake` and `devices` fields to a heartbeat body, each only when the
/// source looked.
pub fn insert_delivery_fields(
    fields: &mut serde_json::Map<String, serde_json::Value>,
    report: &HeartbeatReport,
) {
    if let Some(config_wake) = &report.config_wake {
        fields.insert("config_wake".to_owned(), config_wake_json(config_wake));
    }
    if let Some(devices) = &report.devices {
        fields.insert("devices".to_owned(), devices_json(devices));
    }
    if let Some((http, https)) = report.store_lan_devices {
        let counts = serde_json::json!({ "http": http, "https": https });
        fields.insert("store_lan_devices".to_owned(), counts);
    }
    if let Some(all_sent) = report.all_sent {
        fields.insert("all_sent".to_owned(), all_sent.to_json());
    }
    if let Some(disk) = report.disk {
        fields.insert(
            "disk".to_owned(),
            serde_json::json!({ "free_bytes": disk.free_bytes, "total_bytes": disk.total_bytes }),
        );
    }
}

/// The heartbeat body's `devices` field: one `{device_id, package_version_id, read_at_ms}` per till,
/// `package_version_id` `null` for the release's default package.
#[must_use]
pub fn devices_json(reads: &[DeviceRead]) -> serde_json::Value {
    reads
        .iter()
        .map(|read| {
            serde_json::json!({
                "device_id": read.device_id.to_string(),
                "package_version_id": read.package_version_id,
                "read_at_ms": read.read_at_ms,
            })
        })
        .collect()
}

/// The heartbeat body's `config_wake` field: `delivery`, `samples`, and `p95_ms` and `max_ms` once
/// there is a sample.
#[must_use]
pub fn config_wake_json(report: &ConfigWakeReport) -> serde_json::Value {
    serde_json::json!({
        "delivery": report.delivery.as_wire(),
        "samples": report.samples,
        "p95_ms": report.p95_ms,
        "max_ms": report.max_ms,
    })
}

/// What a heartbeat says about the store's package.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PackageReport {
    /// The package version the store runs, or `None` for the release's default package.
    pub package_version_id: Option<String>,
    /// The last document refused for its package, while the latest one was.
    pub refused: Option<RefusedPackage>,
}

impl PackageReport {
    /// What the store's session and its refusal record say now.
    #[must_use]
    pub fn of<S: EdgeStore>(edge: &Edge<S>) -> Self {
        Self {
            package_version_id: edge
                .session()
                .package
                .as_ref()
                .map(|content| content.package_version_id.to_string()),
            refused: edge.package_standing().refused(),
        }
    }

    /// The report as the heartbeat body's `package` field: `package_version_id` (`null` for the
    /// default package) and, while a document stands refused, `refused`.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let mut fields = serde_json::Map::new();
        fields.insert(
            "package_version_id".to_owned(),
            self.package_version_id.clone().into(),
        );
        if let Some(refused) = &self.refused {
            fields.insert(
                "refused".to_owned(),
                serde_json::json!({
                    "config_version_id": refused.config_version_id,
                    "package_version_id": refused.package_version_id,
                    "reason": refused.refusal.reason(),
                }),
            );
        }
        serde_json::Value::Object(fields)
    }
}

/// What one bound print agent's standing says: which terminal, who answers for it, and how long the
/// oldest ticket nobody has printed has been waiting.
///
/// Whole seconds rather than milliseconds because the thresholds it feeds are minutes, and because a
/// duration that crossed the wire in milliseconds would invite a reader to treat it as precise about
/// an instant that travelled through a heartbeat interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrintAgentStanding {
    /// The terminal a console admin created and a manager bound at the till.
    pub agent_device_id: DeviceId,
    /// The paired device answering for it.
    pub paired_device_id: DeviceId,
    /// How long the oldest still-unacknowledged job has waited, or `None` when nothing is waiting.
    ///
    /// `None` is the healthy answer and is deliberately not zero: an agent with an empty queue and
    /// an agent whose ticket arrived this instant are different states, and only one of them is
    /// about to become an alert.
    pub oldest_unacknowledged_secs: Option<u64>,
}

/// The heartbeat ping the loop rides: POST the store's liveness to the cloud. A seam, so the loop is
/// tested without a socket; the field implementation is an HTTPS POST authenticated with the store's
/// scoped API key.
pub trait HeartbeatTransport: Send + Sync {
    /// Sends one heartbeat carrying `report`.
    ///
    /// # Errors
    ///
    /// [`HeartbeatError`] if the cloud could not be reached or refused the ping.
    fn beat(
        &self,
        report: HeartbeatReport,
    ) -> impl Future<Output = Result<(), HeartbeatError>> + Send;
}

/// Where the loop reads what a heartbeat reports. A seam for the same reason the transport is: the
/// loop is exercised with no store behind it, and the shipped binary passes its [`Edge`].
pub trait HeartbeatSource: Send + Sync {
    /// Gathers what this tick has to say.
    fn report(&self) -> impl Future<Output = HeartbeatReport> + Send;
}

/// The source for a loop with nothing to report — every ping is a bare "I am here". The bootstrap
/// shape, and what the tests that only count pings use.
#[derive(Debug, Default, Clone, Copy)]
pub struct NothingToReport;

impl HeartbeatSource for NothingToReport {
    async fn report(&self) -> HeartbeatReport {
        HeartbeatReport::default()
    }
}

/// The store's own event log, read through the [`Edge`] that owns it.
///
/// A log that cannot be read logs a warning and reports `None` rather than failing the heartbeat —
/// liveness is the ping's first job, and a box that stops saying "I am here" because it could not
/// count its outbox would read as offline, which is a worse lie than an unknown depth. The same rule
/// governs every field a report carries.
///
/// This impl reports no lease generation, because an [`Edge`] alone does not hold one; the shipped
/// binary uses [`StoreReport`], which pairs it with the lease authority.
impl<S> HeartbeatSource for Arc<Edge<S>>
where
    S: EdgeStore + Send + Sync,
{
    async fn report(&self) -> HeartbeatReport {
        HeartbeatReport {
            outbox_depth: outbox_depth(self).await,
            lease_generation: None,
            // An `Edge` alone holds no print-agent record, so this source does not claim a store has
            // no agents — it says it did not look. `StoreReport` is the one that asks.
            print_agents: None,
            package: Some(PackageReport::of(self)),
            config_wake: Some(self.config_wake_standing().report()),
            devices: Some(self.device_reads().snapshot()),
            disk: None,
            store_lan_devices: None,
            all_sent: all_sent(self).await,
        }
    }
}

/// The shipped source: the store's event log **and** the lease generation it holds.
///
/// Two facts from two places, because they live in two places — the outbox depth is a count over the
/// event log, the held generation is a row the box wrote once and never rewrites
/// ([ADR-0108](../../../docs/adr/0108-the-lease-generation-is-authority.md)). Pairing them here
/// keeps the heartbeat one ping rather than two.
#[derive(Debug, Clone)]
pub struct StoreReport<S, L, A> {
    edge: Arc<Edge<S>>,
    lease: L,
    agents: A,
    /// The directory holding the store's database, whose volume's free space each ping carries
    /// (ADR-0284), or `None` to say nothing about it.
    state_dir: Option<std::path::PathBuf>,
    /// Which transport each paired device last used (ADR-0281), or `None` to say nothing.
    store_lan_devices: Option<Arc<DeviceTransports>>,
}

impl<S, L, A> StoreReport<S, L, A> {
    /// Pairs the store's log with the authority that holds its lease and the record of its print
    /// agents.
    pub const fn new(edge: Arc<Edge<S>>, lease: L, agents: A) -> Self {
        Self {
            edge,
            lease,
            agents,
            state_dir: None,
            store_lan_devices: None,
        }
    }

    /// Reports how many paired devices last used HTTP and HTTPS on each ping (ADR-0281).
    #[must_use]
    pub fn with_store_lan_devices(mut self, devices: Arc<DeviceTransports>) -> Self {
        self.store_lan_devices = Some(devices);
        self
    }

    /// Reports the free space of the volume holding `state_dir` on each ping (ADR-0284).
    #[must_use]
    pub fn with_disk(mut self, state_dir: std::path::PathBuf) -> Self {
        self.state_dir = Some(state_dir);
        self
    }
}

impl<S, L, A> HeartbeatSource for StoreReport<S, L, A>
where
    S: EdgeStore + Send + Sync,
    L: LeaseAuthority,
    A: PrintAgents,
{
    async fn report(&self) -> HeartbeatReport {
        let lease_generation = match self.lease.held(self.edge.store_id()).await {
            Ok(held) => held.map(LeaseGeneration::value),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "could not read the held lease generation; the heartbeat reports none"
                );
                None
            }
        };
        // One clock reading for the whole report, so two agents in one ping cannot be aged against
        // two different instants and appear to have waited different lengths for the same ticket.
        let now_ms = SystemClock.now().as_milliseconds_since_epoch();
        let print_agents = match self.agents.backlogs(now_ms).await {
            Ok(backlogs) => Some(standings(&backlogs, now_ms)),
            // Deliberately `None`, not an empty list: a record that could not be read is not a store
            // with no agents, and reporting it as one would clear a standing the console is using.
            Err(error) => {
                tracing::warn!(
                    %error,
                    "could not read the print-agent bindings; the heartbeat says nothing about them"
                );
                None
            }
        };
        // A file-system call, so off the async workers; a task that could not run reads nothing.
        let disk = match self.state_dir.clone() {
            Some(dir) => tokio::task::spawn_blocking(move || crate::disk::read(&dir))
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let all_sent = all_sent(&self.edge).await;
        HeartbeatReport {
            outbox_depth: outbox_depth(&self.edge).await,
            lease_generation,
            print_agents,
            package: Some(PackageReport::of(&self.edge)),
            config_wake: Some(self.edge.config_wake_standing().report()),
            devices: Some(self.edge.device_reads().snapshot()),
            disk,
            store_lan_devices: self
                .store_lan_devices
                .as_ref()
                .map(|seen| seen.counts(now_ms)),
            all_sent,
        }
    }
}

/// Turns the store's instants into the ages the cloud reads, against one `now`.
///
/// Pure and separate from the read above so the arithmetic is testable without a database or a
/// clock — the whole of what this function decides is how long is long, and that is the input to an
/// alert somebody gets woken by.
///
/// A job queued in the *future* — a clock that stepped backwards, which
/// [ADR-0016](../../../docs/adr/0016-time-and-clocks.md) says happens — reports zero rather than
/// wrapping. Zero is "waiting, but not yet long", which is the honest reading of a ticket whose
/// timestamp the store cannot make sense of.
fn standings(backlogs: &[AgentBacklog], now_ms: i64) -> Vec<PrintAgentStanding> {
    backlogs
        .iter()
        .map(|backlog| PrintAgentStanding {
            agent_device_id: backlog.agent,
            paired_device_id: backlog.paired_device,
            oldest_unacknowledged_secs: backlog.oldest_queued_ms.map(|queued_ms| {
                let waited_ms = now_ms.saturating_sub(queued_ms).max(0);
                u64::try_from(waited_ms / 1000).unwrap_or(0)
            }),
        })
        .collect()
}

/// How far behind the store's event publishing is, or `None` if its log could not be read.
///
/// Deliberately not "0 on failure": zero is the *good* answer, so reporting it for a store whose log
/// is unreadable would report the healthiest possible state for the least healthy one.
async fn outbox_depth<S>(edge: &Arc<Edge<S>>) -> Option<u64>
where
    S: EdgeStore + Send + Sync,
{
    match edge.store().outbox_depth(edge.store_id()).await {
        Ok(depth) => {
            // The same depth the status bar grades (ADR-0137): recording it here is what logs a
            // threshold crossing on a box nobody is looking at.
            edge.sync().record_depth(depth, tokio::time::Instant::now());
            Some(depth)
        }
        Err(error) => {
            tracing::warn!(%error, "could not read the outbox depth; the heartbeat reports none");
            None
        }
    }
}

/// Whether nothing waits to be sent, and the last event committed. The last event is read before the outbox:
/// one committed in between waits, or was sent, and either way nothing claimed here is missing.
async fn all_sent<S>(edge: &Edge<S>) -> Option<AllSent>
where
    S: EdgeStore + Send + Sync,
{
    let looked = tokio::time::Instant::now();
    let (store, store_id) = (edge.store(), edge.store_id());
    let read = async {
        let last = match store.chain_head(store_id).await? {
            None => None,
            Some(head) => {
                let before = LogPosition {
                    position: head.seq.saturating_sub(1),
                    event_id: EventId::new(Ulid::from_u128(u128::MAX)),
                };
                let last = store.read_committed(store_id, Some(before), NonZeroU32::MIN);
                match last.await?.first() {
                    Some(event) => Some(event.envelope.event_id),
                    // Sent long ago and no longer kept: there is no event to name.
                    None => return Ok(None),
                }
            }
        };
        let waiting = store.outbox_depth(store_id).await?;
        Ok::<_, pos_ports::PortError>((waiting == 0).then_some(AllSent {
            looked,
            last_event_id: last,
        }))
    };
    read.await.unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read whether everything is sent; the heartbeat does not say");
        None
    })
}

/// The heartbeat client: a transport to the cloud, where to read the report, and the interval
/// between pings.
#[derive(Debug)]
pub struct HeartbeatClient<T, R = NothingToReport> {
    transport: T,
    source: R,
    interval: Duration,
}

impl<T> HeartbeatClient<T, NothingToReport>
where
    T: HeartbeatTransport,
{
    /// Builds a client that pings every `interval` and reports nothing but its liveness.
    pub fn new(transport: T, interval: Duration) -> Self {
        Self {
            transport,
            source: NothingToReport,
            interval,
        }
    }
}

impl<T, R> HeartbeatClient<T, R>
where
    T: HeartbeatTransport,
    R: HeartbeatSource,
{
    /// Builds a client that pings every `interval`, reading each ping's report from `source`.
    pub fn reporting(transport: T, source: R, interval: Duration) -> Self {
        Self {
            transport,
            source,
            interval,
        }
    }

    /// Sends one heartbeat now.
    ///
    /// # Errors
    ///
    /// [`HeartbeatError`] for a transport failure.
    pub async fn beat_once(&self) -> Result<(), HeartbeatError> {
        let report = self.source.report().await;
        self.transport.beat(report).await
    }

    /// Runs the heartbeat loop until `shutdown` resolves: wait `interval`, ping, repeat. A transport
    /// error is logged and the loop continues — the next tick retries, and the store keeps trading on
    /// its last-known-good session while the cloud link is down.
    ///
    /// When `shutdown` resolves the loop stops ticking but the task does not end: it waits for
    /// `drained` and then sends one last beat. See [`Self::farewell`] for why that beat is the whole
    /// point of the parameter.
    pub async fn run<F, D>(self, shutdown: F, drained: D)
    where
        F: Future<Output = ()> + Send,
        D: Future<Output = ()> + Send,
    {
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                () = tokio::time::sleep(self.interval) => {
                    let report = self.source.report().await;
                    if let Err(error) = self.transport.beat(report).await {
                        tracing::warn!(%error, "heartbeat failed; will retry next tick");
                    }
                }
            }
        }
        self.farewell(drained).await;
    }

    /// The one beat a stopping store sends *after* its last drain, released by `drained`.
    ///
    /// # Why a stop needs a beat of its own
    ///
    /// The loop above breaks the instant shutdown resolves, and the publish loop's last drain
    /// (`event_publish::drain_before_stop`) runs *afterwards*. So without this, the tick that
    /// reported a backlog was always the last thing a cleanly-stopping machine said, and the zero it
    /// went on to achieve was never reported to anyone.
    ///
    /// That zero is not cosmetic. It is the signal the cloud waits for to release a handover: a
    /// superseded generation clears only on a beat carrying **both** a drained outbox and the
    /// generation being superseded
    /// ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)). With no beat
    /// after the drain the automatic clear could never fire at all, and every replaced machine would
    /// need a human to confirm what the machine itself already knew.
    ///
    /// # It reports the outbox, not the drain's opinion of the outbox
    ///
    /// `drain_before_stop` returns `()`, and this does not ask it to change. The report is read from
    /// the store the same way every other beat reads it, so a drain that ran out of budget reports
    /// the events it is actually leaving behind rather than a claim about them — and the cloud's
    /// clear, which is guarded on that depth being zero, refuses itself with no error path to plumb.
    /// The durable outbox is the fact; a return value would only be a second, weaker account of it.
    ///
    /// A failure here is logged, never propagated: the beat is the courtesy a stop pays the console,
    /// and a store that cannot pay it simply falls silent, which is what the console already knows
    /// how to read.
    async fn farewell<D>(&self, drained: D)
    where
        D: Future<Output = ()> + Send,
    {
        drained.await;
        let report = self.source.report().await;
        // Logged from a copy taken before the send, because a report now carries a list and is moved
        // into the transport rather than copied into it.
        let (outbox_depth, lease_generation, print_agents) = (
            report.outbox_depth,
            report.lease_generation,
            report.print_agents.as_ref().map(Vec::len),
        );
        match self.transport.beat(report).await {
            Ok(()) => tracing::info!(
                outbox_depth,
                lease_generation,
                print_agents,
                "heartbeat: the stopping store reported its final state"
            ),
            Err(error) => tracing::warn!(
                %error,
                "heartbeat: the stopping store could not report its final state; the console will \
                 see it fall silent rather than stop cleanly, and a handover waiting on this beat \
                 stays open for an operator to close"
            ),
        }
    }
}

#[cfg(test)]
mod tests {

    /// The heartbeat's `package` field: the running version, `null` for the default package, and
    /// the refusal only while a document stands refused (ADR-0189 decision 6).
    #[test]
    fn a_config_wake_report_is_the_delivery_and_the_wake_to_apply_times() {
        use crate::app::{ConfigDelivery, ConfigWakeReport};
        assert_eq!(
            super::config_wake_json(&ConfigWakeReport::default()),
            serde_json::json!({
                "delivery": "CONFIG_DELIVERY_POLL", "samples": 0, "p95_ms": null, "max_ms": null,
            })
        );
        let report = ConfigWakeReport {
            delivery: ConfigDelivery::Wake,
            samples: 12,
            p95_ms: Some(240),
            max_ms: Some(900),
        };
        assert_eq!(
            super::config_wake_json(&report),
            serde_json::json!({
                "delivery": "CONFIG_DELIVERY_WAKE", "samples": 12, "p95_ms": 240, "max_ms": 900,
            })
        );
    }

    /// The heartbeat's `devices` field: each till's last read, the default package as `null`.
    #[test]
    fn a_devices_report_is_each_tills_last_read() {
        use crate::app::DeviceRead;
        use pos_proto::ids::DeviceId;
        use pos_proto::ulid::Ulid;
        let reads = [
            DeviceRead {
                device_id: DeviceId::new(Ulid::from_u128(1)),
                package_version_id: Some("01J00000000000000000000V01".to_owned()),
                read_at_ms: 1_700,
            },
            DeviceRead {
                device_id: DeviceId::new(Ulid::from_u128(2)),
                package_version_id: None,
                read_at_ms: 1_800,
            },
        ];
        assert_eq!(
            super::devices_json(&reads),
            serde_json::json!([
                {
                    "device_id": Ulid::from_u128(1).to_string(),
                    "package_version_id": "01J00000000000000000000V01",
                    "read_at_ms": 1_700,
                },
                {
                    "device_id": Ulid::from_u128(2).to_string(),
                    "package_version_id": null,
                    "read_at_ms": 1_800,
                },
            ])
        );
        assert_eq!(super::devices_json(&[]), serde_json::json!([]));
    }

    #[test]
    fn a_package_report_is_the_running_version_and_any_refusal() {
        use super::PackageReport;
        use crate::app::{PackageRefusal, RefusedPackage};

        assert_eq!(
            PackageReport::default().to_json(),
            serde_json::json!({ "package_version_id": null })
        );
        let report = PackageReport {
            package_version_id: Some("V1".to_owned()),
            refused: Some(RefusedPackage {
                config_version_id: "C2".to_owned(),
                package_version_id: Some("V2".to_owned()),
                refusal: PackageRefusal::NeedsNewerEdge {
                    min_edge_version: "0.15.0".to_owned(),
                },
            }),
        };
        assert_eq!(
            report.to_json(),
            serde_json::json!({
                "package_version_id": "V1",
                "refused": {
                    "config_version_id": "C2",
                    "package_version_id": "V2",
                    "reason": "EDGE_TOO_OLD",
                },
            })
        );
    }
    use super::{
        HeartbeatClient, HeartbeatError, HeartbeatReport, HeartbeatSource, HeartbeatTransport,
        standings,
    };
    use crate::print_agent::AgentBacklog;
    use core::time::Duration;
    use futures_util::poll;
    use pos_proto::ids::DeviceId;
    use pos_proto::ulid::Ulid;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    /// A transport that counts pings and keeps the last report, optionally failing every one.
    #[derive(Default)]
    struct CountingBeat {
        beats: Arc<AtomicUsize>,
        last: Arc<Mutex<Option<HeartbeatReport>>>,
        fail: bool,
    }

    impl HeartbeatTransport for CountingBeat {
        async fn beat(&self, report: HeartbeatReport) -> Result<(), HeartbeatError> {
            if self.fail {
                return Err(HeartbeatError::new("cloud unreachable"));
            }
            *self.last.lock().expect("lock") = Some(report);
            self.beats.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    /// A source whose depth a test can change between reads — the outbox as the drain sees it.
    struct LiveDepth(Arc<AtomicU64>);

    impl HeartbeatSource for LiveDepth {
        async fn report(&self) -> HeartbeatReport {
            HeartbeatReport {
                outbox_depth: Some(self.0.load(Ordering::SeqCst)),
                lease_generation: Some(4),
                print_agents: None,
                package: None,
                config_wake: None,
                devices: None,
                disk: None,
                store_lan_devices: None,
                all_sent: None,
            }
        }
    }

    /// A source that reports a fixed depth, so a test states what the wire should carry.
    struct FixedDepth(Option<u64>);

    impl HeartbeatSource for FixedDepth {
        async fn report(&self) -> HeartbeatReport {
            HeartbeatReport {
                outbox_depth: self.0,
                lease_generation: None,
                print_agents: None,
                package: None,
                config_wake: None,
                devices: None,
                disk: None,
                store_lan_devices: None,
                all_sent: None,
            }
        }
    }

    #[tokio::test]
    async fn beat_once_pings_the_transport() {
        let beats = Arc::new(AtomicUsize::new(0));
        let client = HeartbeatClient::new(
            CountingBeat {
                beats: Arc::clone(&beats),
                ..CountingBeat::default()
            },
            Duration::from_secs(60),
        );
        client.beat_once().await.expect("the ping succeeds");
        assert_eq!(
            beats.load(Ordering::SeqCst),
            1,
            "one ping reached the transport"
        );
    }

    #[tokio::test]
    async fn beat_once_surfaces_a_transport_failure() {
        let client = HeartbeatClient::new(
            CountingBeat {
                fail: true,
                ..CountingBeat::default()
            },
            Duration::from_secs(60),
        );
        assert!(
            client.beat_once().await.is_err(),
            "a transport failure surfaces rather than being swallowed"
        );
    }

    #[tokio::test]
    async fn a_stop_ends_the_loop_at_once_and_sends_exactly_one_last_beat() {
        // An already-resolved shutdown must end the loop at once, before the first interval elapses —
        // so the test never waits on a real timer. The single beat that follows is the farewell, not
        // a tick: an hour-long interval cannot have elapsed in a test that returns immediately.
        let beats = Arc::new(AtomicUsize::new(0));
        let client = HeartbeatClient::new(
            CountingBeat {
                beats: Arc::clone(&beats),
                ..CountingBeat::default()
            },
            Duration::from_secs(3600),
        );
        client.run(async {}, async {}).await;
        assert_eq!(
            beats.load(Ordering::SeqCst),
            1,
            "shutdown wins over the first tick, and the only ping is the one a stop owes the console"
        );
    }

    #[tokio::test]
    async fn the_last_beat_is_sent_after_the_drain_and_reports_what_the_drain_achieved() {
        // The bug this guards, and the reason the drain gets its own signal: beating at the stop
        // reports the backlog the drain is about to clear, and the cloud releases a handover only on
        // a beat carrying a *zero* (ADR-0110). A beat one moment too early keeps every replaced
        // machine's handover open forever.
        let beats = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(None));
        let depth = Arc::new(AtomicU64::new(7));
        let client = HeartbeatClient::reporting(
            CountingBeat {
                beats: Arc::clone(&beats),
                last: Arc::clone(&last),
                fail: false,
            },
            LiveDepth(Arc::clone(&depth)),
            Duration::from_secs(3600),
        );

        let (drained_tx, drained_rx) = tokio::sync::oneshot::channel::<()>();
        let run = client.run(async {}, async move {
            let _ignored = drained_rx.await;
        });
        tokio::pin!(run);

        // One poll takes the loop all the way to waiting on the drain. The stop has landed; the
        // outbox still holds seven events; nothing may have been said yet.
        assert!(
            poll!(&mut run).is_pending(),
            "the loop waits for the drain rather than ending at the stop"
        );
        assert_eq!(
            beats.load(Ordering::SeqCst),
            0,
            "no beat reported the backlog the drain was still working on"
        );

        // The drain empties the outbox and then releases the beat, in that order.
        depth.store(0, Ordering::SeqCst);
        drained_tx
            .send(())
            .expect("the loop still holds the receiver");
        run.await;

        assert_eq!(beats.load(Ordering::SeqCst), 1, "exactly one last beat");
        assert_eq!(
            *last.lock().expect("lock"),
            Some(HeartbeatReport {
                outbox_depth: Some(0),
                lease_generation: Some(4),
                print_agents: None,
                package: None,
                config_wake: None,
                devices: None,
                disk: None,
                store_lan_devices: None,
                all_sent: None,
            }),
            "the last beat carries the drained zero and the generation this box held — the two \
             facts the cloud's clear is keyed on"
        );
    }

    #[tokio::test]
    async fn a_ping_carries_the_reported_outbox_depth() {
        let last = Arc::new(Mutex::new(None));
        let client = HeartbeatClient::reporting(
            CountingBeat {
                last: Arc::clone(&last),
                ..CountingBeat::default()
            },
            FixedDepth(Some(42)),
            Duration::from_secs(60),
        );
        client.beat_once().await.expect("the ping succeeds");
        assert_eq!(
            *last.lock().expect("lock"),
            Some(HeartbeatReport {
                outbox_depth: Some(42),
                lease_generation: None,
                print_agents: None,
                package: None,
                config_wake: None,
                devices: None,
                disk: None,
                store_lan_devices: None,
                all_sent: None,
            }),
            "the depth the source read is the depth the transport sent"
        );
    }

    #[tokio::test]
    async fn a_store_that_cannot_read_its_log_still_pings() {
        // The distinction the whole `Option` exists for: an unreadable log must not become a
        // reported zero (the healthiest possible answer) and must not cost the store its liveness.
        let beats = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(None));
        let client = HeartbeatClient::reporting(
            CountingBeat {
                beats: Arc::clone(&beats),
                last: Arc::clone(&last),
                ..CountingBeat::default()
            },
            FixedDepth(None),
            Duration::from_secs(60),
        );
        client.beat_once().await.expect("the ping succeeds");
        assert_eq!(
            beats.load(Ordering::SeqCst),
            1,
            "the ping still reached the cloud"
        );
        assert_eq!(
            last.lock()
                .expect("lock")
                .as_ref()
                .expect("a report was sent")
                .outbox_depth,
            None,
            "an unreadable log reports nothing rather than zero"
        );
    }

    #[tokio::test]
    async fn a_client_built_without_a_source_reports_nothing() {
        let last = Arc::new(Mutex::new(None));
        let client = HeartbeatClient::new(
            CountingBeat {
                last: Arc::clone(&last),
                ..CountingBeat::default()
            },
            Duration::from_secs(60),
        );
        client.beat_once().await.expect("the ping succeeds");
        assert_eq!(
            *last.lock().expect("lock"),
            Some(HeartbeatReport::default()),
            "the bootstrap shape is a bare liveness ping"
        );
    }

    fn device(seed: u128) -> DeviceId {
        DeviceId::new(Ulid::from_u128(seed))
    }

    /// A minute of milliseconds, so the instants below read as the service they model.
    const MINUTE_MS: i64 = 60_000;

    /// The arithmetic the alert is built on: an age in whole seconds, and nothing at all when the
    /// queue behind an agent is empty.
    #[test]
    fn a_waiting_job_reports_its_age_and_an_empty_queue_reports_nothing() {
        let now_ms = 10 * MINUTE_MS;
        let reported = standings(
            &[
                AgentBacklog {
                    agent: device(1),
                    paired_device: device(11),
                    oldest_queued_ms: Some(now_ms - 6 * MINUTE_MS),
                },
                AgentBacklog {
                    agent: device(2),
                    paired_device: device(12),
                    oldest_queued_ms: None,
                },
            ],
            now_ms,
        );
        assert_eq!(reported.len(), 2);
        assert_eq!(reported[0].agent_device_id, device(1));
        assert_eq!(reported[0].paired_device_id, device(11));
        assert_eq!(
            reported[0].oldest_unacknowledged_secs,
            Some(360),
            "six minutes of waiting is reported as 360 seconds"
        );
        assert_eq!(
            reported[1].oldest_unacknowledged_secs, None,
            "an agent with nothing waiting reports nothing, which is not the same as zero"
        );
    }

    /// A clock that stepped backwards (ADR-0016 says it happens) must not report a ticket as having
    /// waited for the rest of time.
    #[test]
    fn a_job_queued_in_the_future_reports_zero_rather_than_wrapping() {
        let now_ms = 10 * MINUTE_MS;
        let reported = standings(
            &[AgentBacklog {
                agent: device(1),
                paired_device: device(11),
                oldest_queued_ms: Some(now_ms + 5 * MINUTE_MS),
            }],
            now_ms,
        );
        assert_eq!(reported[0].oldest_unacknowledged_secs, Some(0));
    }
}
