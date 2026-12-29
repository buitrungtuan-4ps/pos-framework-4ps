// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The webhook delivery engine: a per-endpoint cursor over the event log.
//!
//! A webhook subscription is **a cursor over the store's event log**, not a queue of pending
//! deliveries (`docs/roadmap.md` P7). Each [`WebhookEndpoint`] holds only its position; the events
//! themselves stay in the durable log. [`deliver_next`] reads one bounded page after the cursor,
//! signs and delivers it, and advances the cursor **only on success**. That single design decision
//! is what makes the exit criterion true: *a dead endpoint falls behind without any memory growth*,
//! because a failed delivery leaves the cursor where it was and buffers nothing — the backlog lives
//! in PostgreSQL, which was going to hold it anyway.
//!
//! Around that spine sit the safety rails, each its own tested module: the [`super::breaker`] that
//! stops a dead endpoint being hammered and disables it after a day, the [`super::sign`] signature
//! and replay window, and the [`super::ssrf`] vetting that ran before the endpoint was ever
//! registered. Endpoints are fully isolated: one owns one cursor and one breaker, so a slow or
//! hostile receiver cannot touch another's delivery.
//!
//! The actual network POST is a [`WebhookTransport`], so the engine is proven here against a fake
//! that records or refuses deliveries; the concrete TLS sender is [ADR-0032](../../../../docs/adr/0032-webhooks.md)'s
//! separate, later piece.

use core::future::Future;
use core::num::NonZeroU32;
use std::collections::BTreeSet;

use pos_ports::PortError;
use pos_ports::event_store::{EventStore, LogPosition};
use pos_proto::ids::StoreId;
use pos_proto::time::Timestamp;
use serde_json::Value;

use super::breaker::{BreakerConfig, BreakerState, CircuitBreaker};
use super::sign::{Signature, SigningSecret, delivery_id, sign};
use super::ssrf::VettedUrl;

/// The default page size: how many events one delivery carries at most.
const DEFAULT_PAGE: u32 = 100;

/// Sends a signed webhook body to a vetted destination.
///
/// The one seam between the engine and the network. An implementation POSTs `body` to `target` with
/// the [`Signature`] as headers ([`super::sign`]), connecting only to `target`'s pre-vetted
/// addresses. `Ok` means the receiver accepted it (a 2xx); any other outcome is an `Err` and the
/// delivery is treated as failed.
pub trait WebhookTransport {
    /// Delivers one signed body.
    ///
    /// `delivery_id` is the receiver's **idempotency key** ([`super::sign::DELIVERY_ID_HEADER`],
    /// production-readiness **R6**), sent as a header when there is one. `None` is for a body that
    /// is not a cursor page and therefore has no stable identity to offer — the alert channel — and
    /// the header is then simply absent rather than carrying a value a receiver could not dedupe on.
    fn deliver(
        &self,
        target: &VettedUrl,
        signature: &Signature,
        delivery_id: Option<&str>,
        body: &[u8],
    ) -> impl Future<Output = Result<(), DeliveryError>> + Send;
}

/// A delivery that did not succeed. Opaque and always retryable — the breaker decides how long to
/// wait, and the cursor does not advance, so a retry re-sends the same page.
#[derive(Debug, Clone, thiserror::Error)]
#[error("webhook delivery failed: {message}")]
pub struct DeliveryError {
    message: String,
}

impl DeliveryError {
    /// Builds a failure with a human-readable reason (a status code, a transport error).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Why a delivery attempt could not even be made into a network call.
#[derive(Debug, thiserror::Error)]
pub enum WebhookError {
    /// The event log could not be read.
    #[error("reading the event log failed: {0}")]
    Store(#[from] PortError),
    /// The batch could not be serialized — an internal invariant failure, since every stored
    /// envelope is serializable.
    #[error("encoding the webhook body failed: {0}")]
    Encode(#[source] serde_json::Error),
}

/// What one [`deliver_next`] attempt did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// A page was delivered and acknowledged; the cursor advanced.
    Delivered {
        /// How many events were in the page.
        events: u32,
    },
    /// Nothing to deliver: the endpoint is caught up.
    Idle,
    /// The breaker is open or the endpoint disabled, so no attempt was made.
    Suppressed,
    /// The delivery was attempted and failed; the cursor did not advance.
    Failed,
}

/// One webhook subscription: where it points, how it signs, and where its cursor sits.
///
/// Holds no delivery buffer by construction — only the cursor — which is what bounds its memory to
/// one page regardless of how far behind it falls.
#[derive(Debug)]
pub struct WebhookEndpoint {
    store_id: StoreId,
    destination: VettedUrl,
    secret: SigningSecret,
    cursor: Option<LogPosition>,
    page: NonZeroU32,
    breaker: CircuitBreaker,
    /// The event types it is sent; empty for every event (roadmap-v3 B6.2).
    event_types: BTreeSet<String>,
}

impl WebhookEndpoint {
    /// Registers an endpoint following `store_id`'s log, delivering to an **already vetted**
    /// `destination` ([`super::ssrf::vet`]).
    #[must_use]
    pub fn register(store_id: StoreId, destination: VettedUrl, secret: SigningSecret) -> Self {
        Self::rehydrate(store_id, destination, secret, None)
    }

    /// Rehydrates an endpoint at a persisted `cursor`, for the dispatch task to resume a subscription
    /// after a restart without replaying from the start of the log. The breaker starts closed — it is
    /// ephemeral in-memory state, and a disabled endpoint is not loaded at all (`load_enabled`).
    #[must_use]
    pub fn rehydrate(
        store_id: StoreId,
        destination: VettedUrl,
        secret: SigningSecret,
        cursor: Option<LogPosition>,
    ) -> Self {
        Self {
            store_id,
            destination,
            secret,
            cursor,
            page: NonZeroU32::new(DEFAULT_PAGE).unwrap_or(NonZeroU32::MIN),
            breaker: CircuitBreaker::new(BreakerConfig::default()),
            event_types: BTreeSet::new(),
        }
    }

    /// The endpoint, sent only the events whose type is one of `event_types`; every event when it is
    /// empty, as an endpoint registered before the filter is (roadmap-v3 B6.2).
    #[must_use]
    pub fn sent_only(mut self, event_types: &[String]) -> Self {
        self.event_types = event_types.iter().cloned().collect();
        self
    }

    /// Whether the endpoint is sent an event of `event_type`.
    fn sends(&self, event_type: &str) -> bool {
        self.event_types.is_empty() || self.event_types.contains(event_type)
    }

    /// Points the endpoint at a freshly re-vetted `destination`, leaving the cursor and breaker
    /// untouched. The dispatch task re-vets before each delivery batch (so DNS rebinding cannot slip a
    /// stale address through), then hands the new addresses here.
    pub fn retarget(&mut self, destination: VettedUrl) {
        self.destination = destination;
    }

    /// Where the last event this endpoint delivered stands, or `None` if it has delivered nothing.
    #[must_use]
    pub fn cursor(&self) -> Option<LogPosition> {
        self.cursor
    }

    /// Shrinks the page, so a test can exercise *two* pages without seeding a hundred events.
    ///
    /// Test-only: production reads [`DEFAULT_PAGE`] and nothing configures it, so a public setter
    /// would be API nobody calls.
    #[cfg(test)]
    fn set_page(&mut self, page: NonZeroU32) {
        self.page = page;
    }

    /// The breaker's current state, for the admin view.
    #[must_use]
    pub fn breaker_state(&self) -> BreakerState {
        self.breaker.state()
    }

    /// Whether the endpoint has been auto-disabled.
    #[must_use]
    pub fn is_disabled(&self) -> bool {
        self.breaker.is_disabled()
    }

    /// Re-enables a disabled endpoint (an operator action) and leaves the cursor untouched, so it
    /// resumes where it fell behind rather than replaying from the start.
    pub fn enable(&mut self) {
        self.breaker.enable();
    }
}

/// Takes every member of staff out of one event, wherever it names one, and the chain link, whose hash
/// covers the record as it was ([ADR-0361](../../../../docs/adr/0361-a-webhook-does-not-say-who-on-the-staff-did-it.md)).
fn leave_out_staff(event: &mut Value) {
    if let Some(envelope) = event.as_object_mut() {
        envelope.remove("chain");
    }
    leave_out_staff_ids(event);
}

fn leave_out_staff_ids(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|name, _| !names_staff(name));
            fields.values_mut().for_each(leave_out_staff_ids);
        }
        Value::Array(items) => items.iter_mut().for_each(leave_out_staff_ids),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Whether a field of this name holds a member of staff's id.
fn names_staff(field: &str) -> bool {
    field == "employee_id" || field.ends_with("_employee_id")
}

/// Attempts to deliver the next page for one endpoint.
///
/// Consults the breaker, reads one page after the cursor, signs it, delivers it, and advances the
/// cursor only if the delivery succeeded. Never buffers: a failure leaves the cursor and the backlog
/// exactly where they were.
///
/// # Errors
///
/// [`WebhookError`] only if the log cannot be read or the batch cannot be encoded — a delivery that
/// the receiver rejects is a normal [`DeliveryOutcome::Failed`], not an error.
pub async fn deliver_next<S, T>(
    store: &S,
    endpoint: &mut WebhookEndpoint,
    transport: &T,
    now: Timestamp,
) -> Result<DeliveryOutcome, WebhookError>
where
    S: EventStore,
    T: WebhookTransport,
{
    if !endpoint.breaker.allow(now) {
        return Ok(DeliveryOutcome::Suppressed);
    }

    // In the order the events arrived; a receiver that needs another orders them by `event_time`
    // (ADR-0349 decision 5).
    let page = store
        .read_committed(endpoint.store_id, endpoint.cursor, endpoint.page)
        .await?;
    let Some(last) = page.last().map(|event| event.position) else {
        return Ok(DeliveryOutcome::Idle);
    };
    // The page's events the endpoint is sent. A page holding none of them is passed over: the
    // cursor moves past it with nothing sent, so a narrow filter never re-reads the same page.
    let batch: Vec<_> = page
        .into_iter()
        .map(|event| event.envelope)
        .filter(|event| endpoint.sends(event.event_type.as_str()))
        .collect();
    if batch.is_empty() {
        endpoint.cursor = Some(last);
        return Ok(DeliveryOutcome::Delivered { events: 0 });
    }

    let mut events = serde_json::to_value(&batch).map_err(WebhookError::Encode)?;
    for event in events.as_array_mut().into_iter().flatten() {
        leave_out_staff(event);
    }
    let body = serde_json::to_vec(&events).map_err(WebhookError::Encode)?;
    let signature = sign(&endpoint.secret, now, &body);
    // The page's idempotency key (production-readiness R6). A failure below leaves the cursor where
    // it is, so the next attempt mints this same id for these same events, and another once more have
    // arrived behind them: a receiver that skips an id it knows then never skips an event it was not sent.
    let delivery_id = batch
        .first()
        .zip(batch.last())
        .map(|(first, last)| delivery_id(endpoint.store_id, first.event_id, last.event_id));

    if transport
        .deliver(
            &endpoint.destination,
            &signature,
            delivery_id.as_deref(),
            &body,
        )
        .await
        .is_ok()
    {
        // Advance only on success, past the whole page read, including any events filtered out.
        endpoint.cursor = Some(last);
        endpoint.breaker.record_success();
        let events = u32::try_from(batch.len()).unwrap_or(u32::MAX);
        Ok(DeliveryOutcome::Delivered { events })
    } else {
        // The receiver refused it. Do not advance — the same page is re-sent next time — and let the
        // breaker decide whether to keep trying.
        endpoint.breaker.record_failure(now);
        Ok(DeliveryOutcome::Failed)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use core::num::NonZeroU32;

    use super::{DeliveryError, DeliveryOutcome, WebhookEndpoint, WebhookTransport, deliver_next};

    use pos_contract_tests::fixtures;
    use pos_fakes::FakeStore;
    use pos_ports::event_store::EventStore;
    use pos_ports::{Transactional as _, TxContext as _};
    use pos_proto::envelope::{EventEnvelope, RawPayload};
    use pos_proto::ids::{EmployeeId, EventId, StoreId};
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;

    use crate::webhook::sign::{SigningSecret, verify};
    use crate::webhook::ssrf::VettedUrl;

    fn store_id() -> StoreId {
        StoreId::new(Ulid::from_u128(0x0ADA))
    }

    /// The last event the endpoint delivered.
    fn delivered(endpoint: &WebhookEndpoint) -> Option<EventId> {
        endpoint.cursor().map(|at| at.event_id)
    }

    fn now() -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(1_700_000_000_000).expect("valid")
    }

    fn destination() -> VettedUrl {
        VettedUrl {
            url: "https://hooks.example.com/pos".to_owned(),
            addresses: vec!["93.184.216.34".parse().expect("addr")],
        }
    }

    async fn seed(store: &FakeStore, count: u32) -> Vec<EventEnvelope<RawPayload>> {
        let events = fixtures::activations(store_id(), 1, count);
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, &events).await.expect("append");
        tx.commit().await.expect("commit");
        events
    }

    /// ADR-0361: the envelope's staff id, a payload's at any depth, and the chain are left out, and the
    /// signature is over the body as sent.
    #[tokio::test]
    async fn a_body_names_no_member_of_staff() {
        let store = FakeStore::new();
        let mut events = fixtures::activations(store_id(), 1, 1);
        let event = events.first_mut().expect("one");
        let staff = EmployeeId::new(Ulid::from_u128(0x57AF));
        event.employee_id = Some(staff);
        event.data = RawPayload::encode(&serde_json::json!({
            "approver_employee_id": staff,
            "parts": [{ "assigned_employee_id": staff, "amount_minor": 1_000 }],
        }))
        .expect("encodes");
        let device_id = event.device_id.to_string();
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, &events).await.expect("append");
        tx.commit().await.expect("commit");
        let page = NonZeroU32::new(10).expect("not zero");
        let log = store.read_committed(store_id(), None, page).await;
        let kept = log.expect("reads").remove(0).envelope;
        assert!(kept.chain.is_some() && kept.employee_id.is_some());

        let secret = SigningSecret::new("s");
        let mut endpoint = WebhookEndpoint::register(store_id(), destination(), secret.clone());
        let transport = FakeTransport::up();
        let sent = deliver_next(&store, &mut endpoint, &transport, now()).await;
        assert_eq!(
            sent.expect("sends"),
            DeliveryOutcome::Delivered { events: 1 }
        );

        let accepted = transport.accepted.lock().expect("lock");
        let (signature, body) = accepted.first().expect("one body");
        assert_eq!(*signature, super::sign(&secret, now(), body));
        let text = core::str::from_utf8(body).expect("text");
        assert!(!text.contains(&staff.to_string()), "{text}");
        let events: serde_json::Value = serde_json::from_slice(body).expect("json");
        assert!(events[0].get("chain").is_none(), "{text}");
        assert_eq!(events[0]["device_id"], device_id);
        assert_eq!(
            events[0]["data"],
            serde_json::json!({ "parts": [{ "amount_minor": 1_000 }] })
        );
    }

    /// ADR-0361 decision 1: a member of staff is left out by the field's name, so every field that holds one
    /// has a name this knows, by its type and by the catalogue's own words.
    #[test]
    fn every_event_names_staff_under_a_name_that_is_left_out() {
        let sources = [
            include_str!("../../../pos-proto/src/events.rs"),
            include_str!("../../../pos-proto/src/events/bill_parts.rs"),
            include_str!("../../../pos-proto/src/events/cash_count.rs"),
            include_str!("../../../pos-proto/src/events/custom_data.rs"),
            include_str!("../../../pos-proto/src/envelope.rs"),
        ];
        let typed = sources.iter().flat_map(|source| source.lines());
        let typed = typed.filter_map(|line| {
            let (field, kind) = line.trim().trim_start_matches("pub ").split_once(": ")?;
            let is_field = field.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            (is_field && kind.contains("EmployeeId")).then_some(field)
        });
        let catalogue = include_str!("../../../../docs/snapshots/events.txt").lines();
        let worded = catalogue.filter_map(|line| line.split_once("field=")?.1.rsplit('.').next());
        let worded = worded.filter(|field| {
            let staff = ["employee", "staff", "cashier", "approver"];
            staff.iter().any(|who| field.contains(who))
        });
        let named: Vec<&str> = typed.chain(worded).collect();
        assert!(
            named.len() >= 5,
            "three fields by type, two by word: {named:?}"
        );
        for field in named {
            assert!(super::names_staff(field), "`{field}` would reach a webhook");
        }
    }

    /// Records the bodies it accepts, and can be flipped to refuse every delivery.
    ///
    /// `delivery_ids` records **every** attempt, refused ones included — the whole point of R6 is
    /// what a retry carries, and a retry is by definition an attempt the receiver did not accept.
    struct FakeTransport {
        accepted: Mutex<Vec<(super::Signature, Vec<u8>)>>,
        delivery_ids: Mutex<Vec<Option<String>>>,
        down: AtomicBool,
    }

    impl FakeTransport {
        fn up() -> Self {
            Self {
                accepted: Mutex::new(Vec::new()),
                delivery_ids: Mutex::new(Vec::new()),
                down: AtomicBool::new(false),
            }
        }

        fn down() -> Self {
            Self {
                accepted: Mutex::new(Vec::new()),
                delivery_ids: Mutex::new(Vec::new()),
                down: AtomicBool::new(true),
            }
        }

        fn calls(&self) -> usize {
            self.accepted.lock().expect("lock").len()
        }

        fn delivery_ids(&self) -> Vec<Option<String>> {
            self.delivery_ids.lock().expect("lock").clone()
        }
    }

    impl WebhookTransport for FakeTransport {
        async fn deliver(
            &self,
            _target: &VettedUrl,
            signature: &super::Signature,
            delivery_id: Option<&str>,
            body: &[u8],
        ) -> Result<(), DeliveryError> {
            self.delivery_ids
                .lock()
                .expect("lock")
                .push(delivery_id.map(ToOwned::to_owned));
            if self.down.load(Ordering::SeqCst) {
                return Err(DeliveryError::new("endpoint down"));
            }
            self.accepted
                .lock()
                .expect("lock")
                .push((signature.clone(), body.to_vec()));
            Ok(())
        }
    }

    /// Roadmap-v3 B6.2: an endpoint that names event types is sent only those, and the cursor moves
    /// past what it is not sent, so a page with none of them is never read again.
    #[tokio::test]
    async fn an_endpoint_naming_event_types_is_sent_only_those() {
        use pos_proto::envelope::EventTypeRef;
        use pos_proto::events::EventType;

        let store = FakeStore::new();
        let mut events = fixtures::activations(store_id(), 1, 3);
        let other = EventType::ALL
            .iter()
            .copied()
            .find(|candidate| candidate.as_str() != events[0].event_type.as_str())
            .expect("the catalogue holds more than one type");
        events[1].event_type = EventTypeRef::from_known(other);
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, &events).await.expect("append");
        tx.commit().await.expect("commit");

        let wanted = [other.as_str().to_owned()];
        let mut endpoint =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("s"))
                .sent_only(&wanted);
        let transport = FakeTransport::up();
        let outcome = deliver_next(&store, &mut endpoint, &transport, now())
            .await
            .expect("deliver");
        assert_eq!(outcome, DeliveryOutcome::Delivered { events: 1 });
        assert_eq!(
            delivered(&endpoint),
            Some(events[2].event_id),
            "past the whole page"
        );
        {
            let accepted = transport.accepted.lock().expect("lock");
            let body = String::from_utf8_lossy(&accepted[0].1).into_owned();
            assert!(body.contains(other.as_str()));
            assert!(!body.contains(events[0].event_type.as_str()));
        }

        // A page holding none of them is passed over: nothing is sent, and the cursor moves on.
        let none = ["no.such.type".to_owned()];
        let mut narrow =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("s"))
                .sent_only(&none);
        let quiet = FakeTransport::up();
        let outcome = deliver_next(&store, &mut narrow, &quiet, now())
            .await
            .expect("deliver");
        assert_eq!(outcome, DeliveryOutcome::Delivered { events: 0 });
        assert_eq!(quiet.calls(), 0);
        assert_eq!(delivered(&narrow), Some(events[2].event_id));
        assert_eq!(
            deliver_next(&store, &mut narrow, &quiet, now())
                .await
                .expect("deliver"),
            DeliveryOutcome::Idle
        );
    }

    #[tokio::test]
    async fn it_delivers_a_page_signs_it_and_advances_the_cursor() {
        let store = FakeStore::new();
        let events = seed(&store, 3).await;
        let secret = SigningSecret::new("shhh");
        let mut endpoint = WebhookEndpoint::register(store_id(), destination(), secret.clone());
        let transport = FakeTransport::up();

        let outcome = deliver_next(&store, &mut endpoint, &transport, now())
            .await
            .expect("deliver");
        assert_eq!(outcome, DeliveryOutcome::Delivered { events: 3 });
        assert_eq!(
            delivered(&endpoint),
            Some(events[2].event_id),
            "cursor advanced to the last event"
        );

        // The receiver got a genuinely signed, verifiable body. Scope the guard so it is released
        // well before the next await.
        {
            let accepted = transport.accepted.lock().expect("lock");
            let (signature, body) = accepted.first().expect("one delivery");
            assert_eq!(
                verify(
                    &secret,
                    signature.timestamp,
                    body,
                    &signature.signature,
                    now()
                ),
                Ok(()),
                "the delivered body carries a valid signature"
            );
        }

        // Caught up now: nothing more to send.
        let idle = deliver_next(&store, &mut endpoint, &transport, now())
            .await
            .expect("deliver");
        assert_eq!(idle, DeliveryOutcome::Idle);
    }

    #[tokio::test]
    async fn an_event_that_arrives_late_is_delivered_once() {
        let store = FakeStore::new();
        let transport = FakeTransport::up();
        let mut endpoint =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("s"));
        let mut outcomes = Vec::new();
        // The second event has a lower id than the first, which is already delivered.
        for seed in [5, 2, 2] {
            let mut tx = store.begin().await.expect("begin");
            store
                .append(&mut tx, &[fixtures::activation(store_id(), seed)])
                .await
                .expect("append");
            tx.commit().await.expect("commit");
            outcomes.push(
                deliver_next(&store, &mut endpoint, &transport, now())
                    .await
                    .expect("deliver"),
            );
        }
        assert_eq!(
            outcomes,
            [
                DeliveryOutcome::Delivered { events: 1 },
                DeliveryOutcome::Delivered { events: 1 },
                DeliveryOutcome::Idle
            ]
        );
    }

    #[tokio::test]
    async fn a_dead_endpoint_falls_behind_without_advancing_or_buffering() {
        let store = FakeStore::new();
        seed(&store, 50).await;
        let mut endpoint =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("shhh"));
        let transport = FakeTransport::down();

        // Hammer it well past the failure threshold.
        let mut failures = 0;
        let mut suppressions = 0;
        for tick in 0..20 {
            let outcome = deliver_next(&store, &mut endpoint, &transport, now())
                .await
                .expect("deliver");
            match outcome {
                DeliveryOutcome::Failed => failures += 1,
                DeliveryOutcome::Suppressed => suppressions += 1,
                other => panic!("unexpected outcome on tick {tick}: {other:?}"),
            }
            // The cursor never moves: the endpoint holds a position, not a backlog.
            assert_eq!(
                endpoint.cursor(),
                None,
                "a dead endpoint never advances its cursor"
            );
        }
        assert!(failures >= 1, "it tried at least once");
        assert!(
            suppressions >= 1,
            "the breaker opened and suppressed further attempts, so a dead endpoint is not hammered"
        );
        assert_eq!(transport.calls(), 0, "nothing was ever accepted");
    }

    #[tokio::test]
    async fn recovery_after_failure_resumes_from_the_cursor_and_catches_up() {
        let store = FakeStore::new();
        let events = seed(&store, 4).await;
        let mut endpoint =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("shhh"));

        // First, the endpoint is down: it fails once and does not advance.
        let down = FakeTransport::down();
        assert_eq!(
            deliver_next(&store, &mut endpoint, &down, now())
                .await
                .expect("deliver"),
            DeliveryOutcome::Failed
        );
        assert_eq!(endpoint.cursor(), None);

        // It comes back: the same page delivers and the cursor catches up to the end.
        let up = FakeTransport::up();
        assert_eq!(
            deliver_next(&store, &mut endpoint, &up, now())
                .await
                .expect("deliver"),
            DeliveryOutcome::Delivered { events: 4 }
        );
        assert_eq!(delivered(&endpoint), Some(events[3].event_id));
    }

    #[tokio::test]
    async fn a_retry_carries_the_same_delivery_id_and_the_next_page_a_different_one() {
        // Production-readiness R6. A failed delivery leaves the cursor where it was, so the retry
        // re-sends the same page with a fresh timestamp and therefore a fresh signature. Without a
        // stable idempotency key the two are indistinguishable to a receiver except by hashing the
        // body — so a receiver that processed the page and then answered late would process it twice.
        let store = FakeStore::new();
        let events = seed(&store, 4).await;
        let mut endpoint =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("shhh"));
        endpoint.set_page(NonZeroU32::new(2).expect("a page of two"));

        // Two refused attempts at the first page, then one that lands.
        let down = FakeTransport::down();
        for _ in 0..2 {
            assert_eq!(
                deliver_next(&store, &mut endpoint, &down, now())
                    .await
                    .expect("deliver"),
                DeliveryOutcome::Failed
            );
        }
        let refused = down.delivery_ids();
        assert_eq!(refused.len(), 2, "both attempts reached the transport");
        assert_eq!(
            refused[0], refused[1],
            "a retry of the same page carries the same idempotency key"
        );

        let up = FakeTransport::up();
        assert_eq!(
            deliver_next(&store, &mut endpoint, &up, now())
                .await
                .expect("deliver"),
            DeliveryOutcome::Delivered { events: 2 }
        );
        let first_page = up.delivery_ids();
        assert_eq!(
            first_page[0], refused[0],
            "and the attempt that finally lands carries it too — the page never changed"
        );
        assert_eq!(
            first_page[0].as_deref(),
            Some(
                format!(
                    "{}.{}.{}",
                    store_id(),
                    events[0].event_id,
                    events[1].event_id
                )
                .as_str()
            ),
            "the key names the store and the page's first and last event, so an operator can read it"
        );

        // The cursor has moved, so the next page is a different delivery.
        let second = FakeTransport::up();
        assert_eq!(
            deliver_next(&store, &mut endpoint, &second, now())
                .await
                .expect("deliver"),
            DeliveryOutcome::Delivered { events: 2 }
        );
        assert_ne!(
            second.delivery_ids()[0],
            first_page[0],
            "a different page is a different delivery, never a repeat of the last key"
        );
    }

    /// A receiver that took a short page and answered too late is asked again once more events have
    /// arrived. Under the same id it would skip the page, and the new events with it.
    #[tokio::test]
    async fn a_page_that_grew_before_its_retry_carries_another_delivery_id() {
        let store = FakeStore::new();
        let mut endpoint =
            WebhookEndpoint::register(store_id(), destination(), SigningSecret::new("s"));
        let transport = FakeTransport::down();
        for seed in [1, 2] {
            let mut tx = store.begin().await.expect("begin");
            store
                .append(&mut tx, &[fixtures::activation(store_id(), seed)])
                .await
                .expect("append");
            tx.commit().await.expect("commit");
            let sent = deliver_next(&store, &mut endpoint, &transport, now()).await;
            assert_eq!(sent.expect("deliver"), DeliveryOutcome::Failed);
        }
        let ids = transport.delivery_ids();
        assert_ne!(ids[0], ids[1], "two events are not the page of one");
    }
}
