// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The webhook dispatch background task ([ADR-0032](../../../../docs/adr/0032-webhooks.md)).
//!
//! One task drives every enabled endpoint across the fleet. Each tick it loads the enabled
//! registrations ([`WebhookEndpointStore::load_enabled`], fleet-wide as the trusted role), and for
//! each one: **re-vets** the URL so it can only connect to a currently-approved address (closing the
//! DNS-rebinding gap, [`super::ssrf`]), then delivers pages after the cursor with [`deliver_next`]
//! until the endpoint is caught up, suppressed, or fails. A successful delivery's new cursor is
//! persisted so a restart resumes where it left off; an endpoint the breaker auto-disables after a
//! day of failure is persisted disabled and dropped, so the next tick's `load_enabled` no longer
//! returns it.
//!
//! The live [`WebhookEndpoint`]s — with their cursors and **breakers** — are held in memory across
//! ticks ([ADR-0032](../../../../docs/adr/0032-webhooks.md): endpoints are runtime state), so the
//! breaker's consecutive-failure and 24-hour windows accumulate across ticks rather than resetting.
//! The database holds only the durable facts: the registration, the cursor, the disabled flag.

use core::future::Future;
use core::num::NonZeroUsize;
use core::time::Duration;
use std::collections::{BTreeMap, HashMap};

use pos_ports::event_store::EventStore;
use pos_proto::determinism::ClockSource;

use super::allowed_hosts::{AllowedHosts, host_of};
use super::dispatch::{DeliveryOutcome, WebhookEndpoint, WebhookTransport, deliver_next};
use super::ssrf::vet_blocking;
use super::store::{PersistedWebhook, WebhookEndpointId, WebhookEndpointStore, WebhookStoreError};
use crate::bounded::bounded;

/// How many pages one endpoint may deliver in a single tick, so a far-behind endpoint catching up
/// cannot starve the rest of the fleet — it resumes next tick from its persisted cursor.
const MAX_PAGES_PER_TICK: u32 = 20;

/// How many hosts a sweep delivers to at once. One host's endpoints are still taken in turn, so a
/// receiver never gets more than one delivery at a time from here.
const HOSTS_AT_ONCE: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// How long one host may hold a sweep before the rest of its endpoints wait for the next one: a few
/// deliveries that time out.
const HOST_BUDGET: Duration = Duration::from_secs(30);

/// How the dispatch loop runs: how often it sweeps, and which hosts it may deliver to.
#[derive(Debug, Clone)]
pub struct DispatchSettings {
    /// The pause between sweeps.
    pub interval: Duration,
    /// The deployment's webhook host allow-list (ADR-0287 decision 5); empty admits any host.
    pub allowed_hosts: AllowedHosts,
}

/// Runs the webhook dispatch loop on `settings.interval` until `shutdown` resolves, taking `now`
/// from `clock`.
///
/// A sweep error (the store is unreachable) is logged and retried next tick rather than crashing the
/// cloud — webhooks falling a tick behind is a far smaller problem than a cloud that will not start.
pub async fn run<S, W, T, C, H>(
    events: S,
    webhooks: W,
    transport: T,
    clock: C,
    health: H,
    settings: DispatchSettings,
    shutdown: impl Future<Output = ()>,
) where
    S: EventStore,
    W: WebhookEndpointStore,
    T: WebhookTransport,
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    let mut fleet = Fleet::default();
    tokio::pin!(shutdown);
    loop {
        let hosts = &settings.allowed_hosts;
        let ok = match sweep(&events, &webhooks, &transport, hosts, &clock, &mut fleet).await {
            Ok(()) => true,
            Err(error) => {
                tracing::error!(%error, "a webhook dispatch sweep failed; will retry next interval");
                false
            }
        };
        let detail = crate::health::tick_detail(
            ok,
            settings.interval.as_secs(),
            serde_json::json!({ "live_endpoints": fleet.endpoints.len() }),
        );
        // Best-effort health telemetry: a failure to record must never crash the dispatch loop.
        if let Err(error) = health
            .record_tick(crate::health::WEBHOOK_DISPATCHER, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording webhook task health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => {
                tracing::info!("webhook dispatch shutting down");
                return;
            }
            () = tokio::time::sleep(settings.interval) => {}
        }
    }
}

/// The endpoints held across sweeps, and when each was last tried.
#[derive(Default)]
struct Fleet {
    endpoints: HashMap<WebhookEndpointId, WebhookEndpoint>,
    /// The sweep each endpoint was last tried in; one never tried is absent, and goes first.
    tried: HashMap<WebhookEndpointId, u64>,
    sweeps: u64,
}

/// One host's endpoints, each with what is held of it.
type Lane = Vec<(PersistedWebhook, Option<WebhookEndpoint>)>;

/// One dispatch pass over the enabled fleet.
///
/// Reconciles the live endpoint set with the store (adding new registrations, dropping ones no longer
/// enabled), re-vets each destination, and delivers what it can. Hosts are worked [`HOSTS_AT_ONCE`] at a
/// time, so one that does not answer holds up its own endpoints and no other's.
async fn sweep<S, W, T, C>(
    events: &S,
    webhooks: &W,
    transport: &T,
    hosts: &AllowedHosts,
    clock: &C,
    fleet: &mut Fleet,
) -> Result<(), WebhookStoreError>
where
    S: EventStore,
    W: WebhookEndpointStore,
    T: WebhookTransport,
    C: ClockSource,
{
    let enabled = webhooks.load_enabled().await?;
    fleet.sweeps = fleet.sweeps.wrapping_add(1);
    // Endpoints no longer enabled (deleted, or auto-disabled on a previous tick) are not taken over.
    let mut held = core::mem::take(&mut fleet.endpoints);
    let mut lanes: BTreeMap<String, Lane> = BTreeMap::new();
    let mut tried = HashMap::with_capacity(enabled.len());
    for persisted in enabled {
        // A host the deployment no longer lists is skipped like an unsafe one (ADR-0287 decision 5),
        // its cursor untouched, so re-listing it resumes delivery where it stopped.
        if !hosts.admits(&persisted.url) {
            tracing::warn!(id = %persisted.id, "skipping a webhook whose host is not in webhook_allowed_hosts");
            continue;
        }
        if let Some(last) = fleet.tried.get(&persisted.id) {
            tried.insert(persisted.id, *last);
        }
        let endpoint = held.remove(&persisted.id);
        lanes
            .entry(host_of(&persisted.url).unwrap_or_default())
            .or_default()
            .push((persisted, endpoint));
    }
    fleet.tried = tried;
    for lane in lanes.values_mut() {
        lane.sort_by_key(|(persisted, _)| fleet.tried.get(&persisted.id).copied().unwrap_or(0));
    }
    let jobs = lanes
        .into_values()
        .map(|lane| dispatch_host(events, webhooks, transport, clock, lane));
    let mut worked = Vec::new();
    bounded(jobs, HOSTS_AT_ONCE, |lane| worked.push(lane)).await;
    for (id, endpoint, reached) in worked.into_iter().flatten() {
        if reached {
            fleet.tried.insert(id, fleet.sweeps);
        }
        if let Some(endpoint) = endpoint {
            fleet.endpoints.insert(id, endpoint);
        }
    }
    Ok(())
}

/// Works one host's endpoints in turn until they are done or [`HOST_BUDGET`] is spent. Those not reached
/// go first in the next sweep, so a slow host reaches all of its endpoints over several.
async fn dispatch_host<S, W, T, C>(
    events: &S,
    webhooks: &W,
    transport: &T,
    clock: &C,
    lane: Lane,
) -> Vec<(WebhookEndpointId, Option<WebhookEndpoint>, bool)>
where
    S: EventStore,
    W: WebhookEndpointStore,
    T: WebhookTransport,
    C: ClockSource,
{
    let until = tokio::time::Instant::now() + HOST_BUDGET;
    let mut worked = Vec::with_capacity(lane.len());
    for (persisted, held) in lane {
        if tokio::time::Instant::now() >= until {
            worked.push((persisted.id, held, false));
            continue;
        }
        // Re-vet before delivering, so a URL that has since repointed at a forbidden address is not
        // delivered to — the endpoint is skipped this tick, its cursor untouched.
        let vetted = match vet_blocking(&persisted.url).await {
            Ok(vetted) => vetted,
            Err(reason) => {
                tracing::warn!(
                    id = %persisted.id,
                    reason = %reason,
                    "skipping a webhook whose URL no longer vets"
                );
                worked.push((persisted.id, held, true));
                continue;
            }
        };
        let mut endpoint = if let Some(mut endpoint) = held {
            endpoint.retarget(vetted);
            endpoint
        } else {
            WebhookEndpoint::rehydrate(
                persisted.store_id,
                vetted,
                persisted.secret.clone(),
                persisted.cursor,
            )
            .sent_only(&persisted.event_types)
        };
        dispatch_one(
            events,
            webhooks,
            transport,
            clock,
            persisted.id,
            &mut endpoint,
            until,
        )
        .await;
        worked.push((persisted.id, Some(endpoint), true));
    }
    worked
}

/// Delivers one endpoint's backlog, up to [`MAX_PAGES_PER_TICK`] pages, persisting each cursor advance
/// and any auto-disable.
async fn dispatch_one<S, W, T, C>(
    events: &S,
    webhooks: &W,
    transport: &T,
    clock: &C,
    id: WebhookEndpointId,
    endpoint: &mut WebhookEndpoint,
    until: tokio::time::Instant,
) where
    S: EventStore,
    W: WebhookEndpointStore,
    T: WebhookTransport,
    C: ClockSource,
{
    for _ in 0..MAX_PAGES_PER_TICK {
        if tokio::time::Instant::now() >= until {
            return;
        }
        let before = endpoint.cursor();
        // Read for each page: a receiver refuses a signature more than a few minutes old.
        match deliver_next(events, endpoint, transport, clock.now()).await {
            Ok(DeliveryOutcome::Delivered { .. }) => {
                // The delivery happened but the cursor did not persist; stop rather than re-deliver
                // the same page in a tight loop, and retry from the stored cursor next tick.
                if endpoint.cursor() != before
                    && let Some(cursor) = endpoint.cursor()
                    && let Err(error) = webhooks.save_cursor(id, cursor).await
                {
                    tracing::error!(%id, %error, "persisting a webhook cursor failed");
                    return;
                }
                // Otherwise keep going: catch up the rest of the backlog this tick, up to the bound.
            }
            Ok(DeliveryOutcome::Idle | DeliveryOutcome::Suppressed) => return,
            Ok(DeliveryOutcome::Failed) => {
                // A day of continuous failure trips the breaker's auto-disable; persist it so the next
                // tick's load_enabled drops the endpoint until an operator re-enables it.
                if endpoint.is_disabled()
                    && let Err(error) = webhooks.set_disabled(id, true).await
                {
                    tracing::error!(%id, %error, "persisting a webhook auto-disable failed");
                }
                return;
            }
            Err(error) => {
                tracing::error!(%id, %error, "reading the event log for a webhook failed");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{AllowedHosts, Fleet, HOST_BUDGET, WebhookEndpointId, sweep};

    use pos_contract_tests::fixtures;
    use pos_fakes::FakeStore;
    use pos_ports::event_store::EventStore;
    use pos_ports::event_store::LogPosition;
    use pos_ports::{Transactional as _, TxContext as _};
    use pos_proto::determinism::ClockSource;
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;

    use crate::webhook::dispatch::{DeliveryError, WebhookTransport};
    use crate::webhook::sign::{Signature, SigningSecret};
    use crate::webhook::ssrf::VettedUrl;
    use crate::webhook::store::{
        PersistedWebhook, WebhookEndpointStore, WebhookStoreError, WebhookSummary,
    };

    fn store_id() -> StoreId {
        StoreId::new(Ulid::from_u128(0x0ADA))
    }

    /// A clock that stands still.
    struct At;

    impl ClockSource for At {
        fn now(&self) -> Timestamp {
            now()
        }
    }

    fn now() -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(1_700_000_000_000).expect("valid")
    }

    async fn seed(store: &FakeStore, count: u32) {
        let events = fixtures::activations(store_id(), 1, count);
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, &events).await.expect("append");
        tx.commit().await.expect("commit");
    }

    /// Records the deliveries it accepts, or refuses them all when down.
    struct FakeTransport {
        deliveries: Mutex<usize>,
        down: AtomicBool,
    }

    impl FakeTransport {
        fn up() -> Self {
            Self {
                deliveries: Mutex::new(0),
                down: AtomicBool::new(false),
            }
        }

        fn count(&self) -> usize {
            *self.deliveries.lock().expect("lock")
        }
    }

    impl WebhookTransport for FakeTransport {
        async fn deliver(
            &self,
            _target: &VettedUrl,
            _signature: &Signature,
            _delivery_id: Option<&str>,
            _body: &[u8],
        ) -> Result<(), DeliveryError> {
            if self.down.load(Ordering::SeqCst) {
                return Err(DeliveryError::new("down"));
            }
            *self.deliveries.lock().expect("lock") += 1;
            Ok(())
        }
    }

    /// A webhook store holding one endpoint, recording the cursor the dispatcher persists.
    #[derive(Default)]
    struct FakeWebhooks {
        rows: Mutex<Vec<PersistedWebhook>>,
    }

    impl FakeWebhooks {
        fn with(endpoint: PersistedWebhook) -> Self {
            Self {
                rows: Mutex::new(vec![endpoint]),
            }
        }

        fn cursor_of(&self, id: WebhookEndpointId) -> Option<LogPosition> {
            self.rows
                .lock()
                .expect("lock")
                .iter()
                .find(|row| row.id == id)
                .and_then(|row| row.cursor)
        }
    }

    impl WebhookEndpointStore for FakeWebhooks {
        async fn insert(&self, _endpoint: &PersistedWebhook) -> Result<(), WebhookStoreError> {
            Ok(())
        }

        async fn end_of_log(
            &self,
            _store_id: StoreId,
        ) -> Result<Option<LogPosition>, WebhookStoreError> {
            Ok(None)
        }

        async fn list_for_tenant(
            &self,
            _tenant_id: TenantId,
        ) -> Result<Vec<WebhookSummary>, WebhookStoreError> {
            Ok(Vec::new())
        }

        async fn delete(
            &self,
            _tenant_id: TenantId,
            _id: WebhookEndpointId,
        ) -> Result<bool, WebhookStoreError> {
            Ok(false)
        }

        async fn load_enabled(&self) -> Result<Vec<PersistedWebhook>, WebhookStoreError> {
            Ok(self
                .rows
                .lock()
                .expect("lock")
                .iter()
                .filter(|row| !row.disabled)
                .cloned()
                .collect())
        }

        async fn save_cursor(
            &self,
            id: WebhookEndpointId,
            cursor: LogPosition,
        ) -> Result<(), WebhookStoreError> {
            for row in self.rows.lock().expect("lock").iter_mut() {
                if row.id == id {
                    row.cursor = Some(cursor);
                }
            }
            Ok(())
        }

        async fn set_disabled(
            &self,
            id: WebhookEndpointId,
            disabled: bool,
        ) -> Result<(), WebhookStoreError> {
            for row in self.rows.lock().expect("lock").iter_mut() {
                if row.id == id {
                    row.disabled = disabled;
                }
            }
            Ok(())
        }
    }

    /// A persisted endpoint pointing at a public IP literal (so re-vetting needs no DNS).
    fn endpoint(id: u128) -> PersistedWebhook {
        PersistedWebhook {
            id: WebhookEndpointId::new(Ulid::from_u128(id)),
            tenant_id: TenantId::new(Ulid::from_u128(0x7E)),
            store_id: store_id(),
            url: "https://93.184.216.34/hook".to_owned(),
            secret: SigningSecret::new("shhh"),
            cursor: None,
            disabled: false,
            event_types: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_sweep_delivers_the_backlog_and_persists_the_cursor() {
        let events = FakeStore::new();
        seed(&events, 3).await;
        let id = WebhookEndpointId::new(Ulid::from_u128(0xE1));
        let webhooks = FakeWebhooks::with(endpoint(0xE1));
        let transport = FakeTransport::up();
        let mut live = Fleet::default();

        sweep(
            &events,
            &webhooks,
            &transport,
            &AllowedHosts::default(),
            &At,
            &mut live,
        )
        .await
        .expect("sweep");

        assert_eq!(transport.count(), 1, "the backlog delivered in one page");
        assert!(
            webhooks.cursor_of(id).is_some(),
            "a successful delivery persisted the new cursor, so a restart resumes from it"
        );
        assert!(
            live.endpoints.contains_key(&id),
            "the endpoint is held live across ticks"
        );

        // A second sweep with nothing new is idle: no further delivery.
        sweep(
            &events,
            &webhooks,
            &transport,
            &AllowedHosts::default(),
            &At,
            &mut live,
        )
        .await
        .expect("second sweep");
        assert_eq!(transport.count(), 1, "caught up, so nothing more is sent");
    }

    #[tokio::test]
    async fn a_url_that_no_longer_vets_is_skipped_not_delivered() {
        let events = FakeStore::new();
        seed(&events, 2).await;
        let id = WebhookEndpointId::new(Ulid::from_u128(0xE2));
        let mut row = endpoint(0xE2);
        // A URL that re-vets to a forbidden (loopback) address — an IP literal, so still no DNS.
        row.url = "https://127.0.0.1/hook".to_owned();
        let webhooks = FakeWebhooks::with(row);
        let transport = FakeTransport::up();
        let mut live = Fleet::default();

        sweep(
            &events,
            &webhooks,
            &transport,
            &AllowedHosts::default(),
            &At,
            &mut live,
        )
        .await
        .expect("sweep");

        assert_eq!(
            transport.count(),
            0,
            "a now-unsafe URL is never delivered to"
        );
        assert!(
            webhooks.cursor_of(id).is_none(),
            "and its cursor is untouched"
        );
        assert!(!live.endpoints.contains_key(&id), "it is not held live");
    }

    #[tokio::test]
    async fn a_host_outside_the_allow_list_is_skipped_not_delivered() {
        let events = FakeStore::new();
        seed(&events, 2).await;
        let id = WebhookEndpointId::new(Ulid::from_u128(0xE3));
        let webhooks = FakeWebhooks::with(endpoint(0xE3));
        let transport = FakeTransport::up();
        let mut live = Fleet::default();
        let elsewhere = AllowedHosts::new(&["hooks.example.com".to_owned()]).unwrap_or_default();

        sweep(&events, &webhooks, &transport, &elsewhere, &At, &mut live)
            .await
            .expect("sweep");
        assert_eq!(
            transport.count(),
            0,
            "an unlisted host is never delivered to"
        );
        assert!(
            webhooks.cursor_of(id).is_none(),
            "and its cursor is untouched"
        );

        let listed = AllowedHosts::new(&["93.184.216.34".to_owned()]).unwrap_or_default();
        sweep(&events, &webhooks, &transport, &listed, &At, &mut live)
            .await
            .expect("sweep");
        assert_eq!(transport.count(), 1, "listing the host resumes delivery");
    }

    /// Takes ten seconds to fail at one host, as one that does not answer does, and accepts at any other.
    #[derive(Default)]
    struct OneHostDown {
        tried: Mutex<Vec<String>>,
        accepted: Mutex<Option<tokio::time::Instant>>,
    }

    impl WebhookTransport for OneHostDown {
        async fn deliver(
            &self,
            target: &VettedUrl,
            _signature: &Signature,
            _delivery_id: Option<&str>,
            _body: &[u8],
        ) -> Result<(), DeliveryError> {
            if target.url.contains("93.184.216.34") {
                self.tried.lock().expect("lock").push(target.url.clone());
                tokio::time::sleep(core::time::Duration::from_secs(10)).await;
                return Err(DeliveryError::new("no answer"));
            }
            *self.accepted.lock().expect("lock") = Some(tokio::time::Instant::now());
            Ok(())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_host_that_does_not_answer_holds_up_only_itself() {
        let events = FakeStore::new();
        seed(&events, 1).await;
        let mut rows: Vec<PersistedWebhook> = (1..=7)
            .map(|n| PersistedWebhook {
                url: format!("https://93.184.216.34/hook/{n}"),
                ..endpoint(n)
            })
            .collect();
        rows.push(PersistedWebhook {
            url: "https://8.8.8.8/hook".to_owned(),
            ..endpoint(8)
        });
        let webhooks = FakeWebhooks {
            rows: Mutex::new(rows),
        };
        let transport = OneHostDown::default();
        let mut live = Fleet::default();
        let hosts = AllowedHosts::default();

        let started = tokio::time::Instant::now();
        sweep(&events, &webhooks, &transport, &hosts, &At, &mut live)
            .await
            .expect("sweep");
        let accepted = transport.accepted.lock().expect("lock").expect("accepted");
        assert!(accepted - started < core::time::Duration::from_secs(1));
        assert_eq!(started.elapsed(), HOST_BUDGET, "three that time out");

        for _ in 0..2 {
            sweep(&events, &webhooks, &transport, &hosts, &At, &mut live)
                .await
                .expect("sweep");
        }
        let tried = transport.tried.lock().expect("lock");
        let reached: std::collections::BTreeSet<_> = tried.iter().collect();
        assert_eq!(
            reached.len(),
            7,
            "each is reached within three sweeps: {tried:?}"
        );
    }
}
