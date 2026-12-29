// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud→store order relay ([ADR-0061](../../../docs/adr/0061-order-relay.md)).
//!
//! [ADR-0056](../../../docs/adr/0056-public-order-intake.md) built the public intake and said the
//! binary's `OrderIn` is "the cloud→store relay"; this is it. The store's edge is the real
//! [`OrderIn`] implementor (it reprices, routes to the kitchen, and accepts offline); the cloud can
//! only get the order to the store and relay what the store decided, and it must do so **without**
//! pushing into the store — `docs/architecture.md` §3 keeps the store outbound-only so a 4G/CGNAT
//! box needs no port-forward.
//!
//! So the relay is a **durable per-store queue the store pulls**:
//!
//! * [`OrderRelay`] implements [`OrderIn`]. `submit` enqueues idempotently on
//!   `(tenant, store, channel, reference)` and then **parks** up to the store's configured deadline
//!   waiting for the store to report an acceptance — returning it (a `201`/`200`) if it arrives, or
//!   [`PortError::unavailable`] (a `503`) on timeout **with the order still queued**. `look_up` reads
//!   the recorded acceptance, which is the port's stated resolution path for a timed-out caller.
//! * The store, over its own outbound sync channel, pulls the pending batch
//!   (`GET /sync/stores/{id}/orders`, a bounded long-poll) and reports each outcome back
//!   (`POST /sync/stores/{id}/orders/{queued_id}/ack`) — [`orders_sync_router`], behind the
//!   deny-by-default [`Scope::RelayOrders`].
//!
//! The same held request tells the store that its configuration changed ([`config_news`]), whether or
//! not the store takes orders this way.
//!
//! The per-store `store.order_relay.{enabled,wait_ms}` knobs are read from the config tree
//! ([ADR-0033](../../../docs/adr/0033-config-tree.md)), so an operator turns intake on/off or tunes
//! the wait for one store from the dashboard, with no deploy.

use core::future::Future;
use core::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};

use pos_ports::PortError;
use pos_ports::order_in::{
    ExternalReference, InboundOrder, InboundOrderLine, OrderAcceptance, OrderIn,
};
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{ConfigVersionId, OrderId, StoreId, TenantId};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::qr::PublishedQr;
use pos_proto::wire_enum::Open;
use pos_proto::{SalesChannel, Ulid};

use store_postgres::ORDER_EXPIRED;

use crate::auth::apikey::{ApiKeyStore, Scope};
use crate::auth::bearer::{authenticate, require_scope, require_store};
use crate::config_tree::ConfigTreeStore;
use crate::http::{api_error, parse_ulid_fields};
use crate::orders::StoreDirectory;
use crate::published_nodes::PublishedNodes;
use crate::wake::RelayWake;

pub mod config_news;

use config_news::{CONFIG_VERSION_HEADER, ConfigNews};

/// The default the relay parks for when a store publishes no `store.order_relay.wait_ms`.
const DEFAULT_WAIT_MS: u64 = 3000;
/// How often a waiter re-reads the queue **when no wake arrives**
/// ([ADR-0062](../../../docs/adr/0062-the-relay-wake.md)).
///
/// This is the fallback, not the mechanism: both loops are woken by [`RelayWake`] the moment their
/// row is written, and this timer is what makes a lost or never-sent signal slow rather than wrong.
/// It is deliberately far longer than the 100 ms ADR-0061 shipped — that constant was the *only* way
/// a waiter learned anything, and it cost about ten queries a second per store, forever.
const FALLBACK_INTERVAL: Duration = Duration::from_secs(5);

/// The park's fallback re-read interval for a given deadline.
///
/// The park's re-read count is `wait / interval`, so an interval at or above the deadline computes to
/// **zero re-reads** and silently removes the safety net the fallback exists to be. Clamping to half
/// the deadline guarantees at least two.
fn fallback_for(wait: Duration) -> Duration {
    FALLBACK_INTERVAL
        .min(wait / 2)
        .max(Duration::from_millis(1))
}
/// How long the store-facing long-poll holds an empty pull open before answering `[]`.
const LONGPOLL_CAP: Duration = Duration::from_secs(20);
/// How many pending orders a single pull returns.
const PULL_BATCH: u32 = 32;

// ---------------------------------------------------------------------------------------------
// The stored shapes
// ---------------------------------------------------------------------------------------------

/// The internal id of a queued order — the handle the store's ack path names. Distinct from the
/// caller's `(channel, reference)`, which stays the idempotency and look-up key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OrderQueueId(Ulid);

impl OrderQueueId {
    /// Wraps a ULID as a queued-order id.
    #[must_use]
    pub const fn new(ulid: Ulid) -> Self {
        Self(ulid)
    }

    /// The underlying ULID.
    #[must_use]
    pub const fn as_ulid(self) -> Ulid {
        self.0
    }
}

impl core::fmt::Display for OrderQueueId {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// A queued order's payload, in a serializable wire form — what the queue stores and the store pulls.
/// The domain [`InboundOrder`] is not `Serialize` (its `GuestNote` cannot enter the event log), so
/// the relay carries this explicit shape; the guest note rides along to the store here (this is order
/// delivery, not the log) and never touches the event stream.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct QueuedOrderPayload {
    /// The caller's reference — the idempotency key, scoped by channel.
    pub external_reference: String,
    /// The channel the order arrived on (an open enum's wire token).
    pub sales_channel: String,
    /// The store to make it.
    pub store_id: String,
    /// The table, for a QR order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub table_id: Option<String>,
    /// The recipient side-table id, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub subject_id: Option<String>,
    /// The vendor a delivery order came through, an opaque id (ADR-0215 decision 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub vendor_id: Option<String>,
    /// The requested lines.
    pub lines: Vec<QueuedOrderLine>,
    /// When the caller says it was placed (ms since the Unix epoch).
    pub placed_at_ms: i64,
}

/// One line of a [`QueuedOrderPayload`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct QueuedOrderLine {
    /// The menu item ordered.
    pub menu_item_id: String,
    /// How many, in thousandths.
    pub quantity_milli: i64,
    /// Chosen modifiers.
    #[serde(default)]
    #[schema(required = true)]
    pub modifier_menu_item_ids: Vec<String>,
    /// The price the caller quoted, advisory only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub quoted_unit_price: Option<MoneyPayload>,
    /// The guest's free-text note; stays at the store, never the event log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub note: Option<String>,
}

/// A money value on the wire.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct MoneyPayload {
    /// ISO 4217 currency code.
    pub currency_code: String,
    /// The amount in the currency's minor unit.
    pub amount_minor: i64,
}

impl QueuedOrderPayload {
    /// The wire form of a domain [`InboundOrder`], for enqueueing.
    #[must_use]
    pub fn from_inbound(order: &InboundOrder) -> Self {
        Self {
            external_reference: order.external_reference.as_str().to_owned(),
            sales_channel: order.sales_channel.as_wire().to_owned(),
            store_id: order.store_id.to_string(),
            table_id: order.table_id.map(|id| id.to_string()),
            subject_id: order.subject_id.map(|id| id.to_string()),
            vendor_id: order.vendor_id.map(|id| id.to_string()),
            lines: order
                .lines
                .iter()
                .map(QueuedOrderLine::from_inbound)
                .collect(),
            placed_at_ms: order.placed_at.as_milliseconds_since_epoch(),
        }
    }
}

impl QueuedOrderLine {
    fn from_inbound(line: &InboundOrderLine) -> Self {
        Self {
            menu_item_id: line.menu_item_id.to_string(),
            quantity_milli: line.quantity.as_milli(),
            modifier_menu_item_ids: line
                .modifier_menu_item_ids
                .iter()
                .map(ToString::to_string)
                .collect(),
            quoted_unit_price: line.quoted_unit_price.map(|money| MoneyPayload {
                currency_code: money.currency_code.as_str().to_owned(),
                amount_minor: money.amount_minor,
            }),
            note: line.note.as_ref().map(|note| note.as_str().to_owned()),
        }
    }
}

/// A serializable [`OrderAcceptance`] — what the store reports and the relay records and replays.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct AcceptanceRecord {
    /// The store's order id.
    pub order_id: String,
    /// Whether the store's call created it (vs an idempotent repeat).
    pub created: bool,
    /// The queue number, for a channel that issues one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_number: Option<u32>,
    /// The store's authoritative total.
    pub total: MoneyPayload,
    /// Whether the store's price differed from the caller's quote.
    pub repriced: bool,
    /// Whether staff must confirm before the kitchen sees it.
    pub awaiting_staff_confirmation: bool,
}

impl AcceptanceRecord {
    /// The record of a domain [`OrderAcceptance`].
    #[must_use]
    pub fn from_acceptance(acceptance: &OrderAcceptance) -> Self {
        Self {
            order_id: acceptance.order_id.to_string(),
            created: acceptance.created,
            queue_number: acceptance.queue_number,
            total: MoneyPayload {
                currency_code: acceptance.total.currency_code.as_str().to_owned(),
                amount_minor: acceptance.total.amount_minor,
            },
            repriced: acceptance.repriced,
            awaiting_staff_confirmation: acceptance.awaiting_staff_confirmation,
        }
    }

    /// Back to a domain [`OrderAcceptance`], or `None` if a stored field will not parse (a corrupt
    /// row — treated as no acceptance rather than a panic).
    #[must_use]
    pub fn to_acceptance(&self) -> Option<OrderAcceptance> {
        Some(OrderAcceptance {
            order_id: self.order_id.parse::<OrderId>().ok()?,
            created: self.created,
            queue_number: self.queue_number,
            total: Money {
                currency_code: CurrencyCode::parse(&self.total.currency_code).ok()?,
                amount_minor: self.total.amount_minor,
            },
            repriced: self.repriced,
            awaiting_staff_confirmation: self.awaiting_staff_confirmation,
        })
    }
}

/// What a store reported for a pulled order: an acceptance, or a refusal it decided locally.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum StoreOutcome {
    /// The store accepted (or idempotently matched) the order.
    Accepted(AcceptanceRecord),
    /// The store refused it — an unknown item, a closed store, a rate limit. `status` is the
    /// [`pos_proto::error::ErrorStatus`] wire name so the caller sees the same class the port defines.
    Rejected {
        /// The refusal class (`invalid_argument`, `failed_precondition`, …).
        status: String,
        /// A human-readable reason.
        message: String,
    },
}

/// The longest refusal sentence kept of a store's answer, in characters.
const LONGEST_REFUSAL: usize = 300;

impl StoreOutcome {
    /// The outcome as the queue keeps it: a refusal's sentence cut to [`LONGEST_REFUSAL`], so an answer cannot
    /// be used to keep more (ADR-0367 decision 3).
    #[must_use]
    pub fn kept(self) -> Self {
        match self {
            Self::Rejected { status, message } => Self::Rejected {
                status,
                message: message.chars().take(LONGEST_REFUSAL).collect(),
            },
            accepted @ Self::Accepted(_) => accepted,
        }
    }
}

/// A queued order's current state, as the store persists it.
#[derive(Debug, Clone, PartialEq)]
pub enum OrderStatus {
    /// Enqueued, not yet reported by the store.
    Pending,
    /// The store reported an outcome.
    Reported(StoreOutcome),
}

/// A row of the order queue.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderRecord {
    /// The internal id (the store's ack handle).
    pub queued_id: OrderQueueId,
    /// The current state.
    pub status: OrderStatus,
}

/// One pending order handed to a pulling store.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingOrder {
    /// The ack handle.
    pub queued_id: OrderQueueId,
    /// The order to make.
    pub payload: QueuedOrderPayload,
    /// It was handed over before and has expired since (ADR-0348 decision 4).
    pub late: bool,
}

// ---------------------------------------------------------------------------------------------
// The persistence seam
// ---------------------------------------------------------------------------------------------

/// The durable per-store order queue ([ADR-0061](../../../docs/adr/0061-order-relay.md)). One row per
/// `(tenant, store, sales_channel, external_reference)` — the port's idempotency key — so a resubmit
/// converges on one order. Backed by `store-postgres` (RLS-isolated by tenant) in the binary and an
/// in-memory fake in tests.
pub trait OrderQueueStore: Send + Sync {
    /// Inserts a pending order if `(tenant, store, channel, reference)` is new, else returns the
    /// existing row unchanged. Idempotent: the caller's retry, and the queue's own at-least-once
    /// delivery, both converge here. With `expires_after_secs`, the order is refused as expired if no
    /// pull has handed it to the store by then, and the same offer sent again opens it afresh
    /// (ADR-0348).
    ///
    /// # Errors
    ///
    /// [`PortError`] if the queue could not be read or written.
    fn enqueue(
        &self,
        tenant: TenantId,
        queued_id: OrderQueueId,
        payload: &QueuedOrderPayload,
        expires_after_secs: Option<u32>,
    ) -> impl Future<Output = Result<OrderRecord, PortError>> + Send;

    /// The current row for `(tenant, store, channel, reference)`, or `None` if nothing was enqueued.
    /// Backs `submit`'s park poll and `look_up`.
    ///
    /// # Errors
    ///
    /// [`PortError`] if the queue could not be read.
    fn outcome(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        sales_channel: &str,
        external_reference: &str,
    ) -> impl Future<Output = Result<Option<OrderRecord>, PortError>> + Send;

    /// Up to `limit` pending orders for a store, oldest first — the store's pull.
    ///
    /// # Errors
    ///
    /// [`PortError`] if the queue could not be read.
    fn pull_pending(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<PendingOrder>, PortError>> + Send;

    /// Records a store's outcome for a pending order, by its `queued_id`. Returns whether a pending
    /// row was updated — `false` for an unknown id or one already reported (acking twice is a no-op).
    ///
    /// # Errors
    ///
    /// [`PortError`] if the queue could not be written.
    fn record_outcome(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        queued_id: OrderQueueId,
        outcome: &StoreOutcome,
    ) -> impl Future<Output = Result<bool, PortError>> + Send;
}

// ---------------------------------------------------------------------------------------------
// The relay: an OrderIn over the queue
// ---------------------------------------------------------------------------------------------

/// The cloud→store relay. Implements [`OrderIn`] over the durable queue: `submit` enqueues and parks;
/// `look_up` reads the recorded acceptance. Resolves the owning tenant and the per-store config from
/// the config tree itself, so it satisfies the tenant-agnostic port signature.
#[derive(Clone)]
pub struct OrderRelay<D, T, Q, C, W> {
    directory: D,
    config_trees: T,
    /// What the relay reads of each store's configuration, held while its version stands.
    published: PublishedNodes,
    queue: Q,
    clock: C,
    /// The signal a parked `submit` waits on, shared with the store-facing router that raises it
    /// ([ADR-0062](../../../docs/adr/0062-the-relay-wake.md)).
    wake: W,
}

impl<D, T, Q, C, W> core::fmt::Debug for OrderRelay<D, T, Q, C, W> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_struct("OrderRelay").finish_non_exhaustive()
    }
}

/// The per-store relay behaviour read from config.
struct RelayConfig {
    enabled: bool,
    wait: Duration,
    /// How long a guest's order waits to be handed over; `None` for ever. Read for the QR channel only.
    guest_expiry_secs: Option<u32>,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            wait: Duration::from_millis(DEFAULT_WAIT_MS),
            guest_expiry_secs: PublishedQr::default().queued_order_expiry_secs(),
        }
    }
}

impl<D, T, Q, C, W> OrderRelay<D, T, Q, C, W>
where
    D: StoreDirectory + Clone,
    T: ConfigTreeStore + Clone + Sync,
    Q: OrderQueueStore + Clone,
    C: ClockSource + Clone,
    W: RelayWake,
{
    /// Builds a relay over the store→tenant directory, the config tree, the order queue, a clock
    /// (which stamps the time half of a queued order's id), and the wake a parked `submit` waits on.
    ///
    /// The wake must be the **same instance** the store-facing router holds, or a park will only ever
    /// resolve on its fallback timer.
    pub fn new(directory: D, config_trees: T, queue: Q, clock: C, wake: W) -> Self {
        Self {
            directory,
            config_trees,
            published: PublishedNodes::default(),
            queue,
            clock,
            wake,
        }
    }

    /// The owning tenant of a store, or a `PortError` when it is unknown to the relay (no config has
    /// been published to it) or the directory is unreadable.
    async fn tenant_of(&self, store_id: StoreId) -> Result<TenantId, PortError> {
        match self.directory.tenant_of(store_id).await {
            Ok(Some(tenant)) => Ok(tenant),
            Ok(None) => Err(PortError::failed_precondition(
                pos_ports::PortName::OrderIn,
                "the store is not configured for order intake",
            )),
            Err(error) => Err(error),
        }
    }

    /// Reads `store.order_relay.{enabled,wait_ms}` from the store's effective config, tolerating any
    /// shape: an absent or malformed value falls back to the default rather than failing intake.
    async fn config_for(&self, tenant: TenantId, store_id: StoreId) -> RelayConfig {
        let Some(published) = self
            .published
            .read(&self.config_trees, tenant, store_id)
            .await
        else {
            return RelayConfig::default();
        };
        let effective = published.nodes;
        let node = effective.get("order_relay");
        let default = RelayConfig::default();
        RelayConfig {
            enabled: node
                .and_then(|relay| relay.get("enabled"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(default.enabled),
            wait: node
                .and_then(|relay| relay.get("wait_ms"))
                .and_then(serde_json::Value::as_u64)
                .map_or(default.wait, Duration::from_millis),
            guest_expiry_secs: effective
                .get(PublishedQr::NODE)
                .and_then(PublishedQr::guardrails)
                .unwrap_or_default()
                .queued_order_expiry_secs(),
        }
    }
}

impl<D, T, Q, C, W> OrderIn for OrderRelay<D, T, Q, C, W>
where
    D: StoreDirectory + Clone + Send + Sync,
    T: ConfigTreeStore + Clone + Send + Sync,
    Q: OrderQueueStore + Clone + Send + Sync,
    C: ClockSource + Clone + Send + Sync,
    W: RelayWake,
{
    async fn submit(&self, order: &InboundOrder) -> Result<OrderAcceptance, PortError> {
        let tenant = self.tenant_of(order.store_id).await?;
        let config = self.config_for(tenant, order.store_id).await;
        if !config.enabled {
            return Err(PortError::failed_precondition(
                pos_ports::PortName::OrderIn,
                "order intake is disabled for this store",
            ));
        }

        let channel = order.sales_channel.as_wire();
        let reference = order.external_reference.as_str();

        // Enqueue idempotently. A row that already carries an outcome (a repeat, or a store that
        // reported between our reads) short-circuits the park.
        let queued_id =
            OrderQueueId::new(mint_ulid(self.clock.now().as_milliseconds_since_epoch())?);
        let payload = QueuedOrderPayload::from_inbound(order);
        // A guest can walk to the counter, so their order does not wait for a store that is away; a
        // marketplace's does (ADR-0061, ADR-0348 decision 2).
        let expires_after = (order.sales_channel.known() == SalesChannel::Qr)
            .then_some(config.guest_expiry_secs)
            .flatten();
        let record = self
            .queue
            .enqueue(tenant, queued_id, &payload, expires_after)
            .await?;
        if let Some(result) = outcome_to_result(&record.status) {
            return result;
        }

        // Subscribe on the row's real id — `enqueue` is idempotent, so a repeat submit gets back the
        // id of the row that already exists rather than the one minted above, and parking on the
        // wrong id would wait out the whole deadline. Taken *before* the first read, so an outcome
        // landing in between is buffered rather than missed (ADR-0062).
        let parked = self.wake.subscribe_reported(tenant, record.queued_id);

        // The store is told there is something to collect, so its long-poll returns now rather than
        // on its own timer.
        self.wake.queued(tenant, order.store_id);

        // Park until the store reports or the deadline passes. The order stays queued either way, so
        // a timeout is `Unavailable` (a 503) and the caller resolves via `look_up`.
        //
        // The wake resolves this the instant the ack commits; the fallback interval is what a lost
        // signal costs, and `fallback_for` guarantees at least two re-reads inside any deadline.
        let fallback = fallback_for(config.wait);
        // The deadline is a point in time, not a count of slices. Adding each slice's *nominal*
        // length to a running total would charge a wake that landed after 2 ms for the whole
        // interval, so one early wake would eat most of the caller's deadline.
        let deadline = tokio::time::Instant::now() + config.wait;
        let mut parked = parked;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let _woke = self
                .wake
                .wait_reported(parked, fallback.min(remaining))
                .await;
            // Re-subscribe for the next slice *before* re-reading, never after: an outcome that
            // commits between this read and the next wait has to be buffered rather than missed.
            parked = self.wake.subscribe_reported(tenant, record.queued_id);
            if let Some(found) = self
                .queue
                .outcome(tenant, order.store_id, channel, reference)
                .await?
                && let Some(result) = outcome_to_result(&found.status)
            {
                return result;
            }
        }
        Err(PortError::unavailable(
            pos_ports::PortName::OrderIn,
            "the store has not yet confirmed the order; look it up to resolve",
        ))
    }

    async fn look_up(
        &self,
        store_id: StoreId,
        sales_channel: Open<SalesChannel>,
        external_reference: &ExternalReference,
    ) -> Result<Option<OrderAcceptance>, PortError> {
        let tenant = self.tenant_of(store_id).await?;
        let found = self
            .queue
            .outcome(
                tenant,
                store_id,
                sales_channel.as_wire(),
                external_reference.as_str(),
            )
            .await?;
        match found.map(|record| record.status) {
            Some(OrderStatus::Reported(StoreOutcome::Accepted(record))) => {
                Ok(record.to_acceptance())
            }
            // Pending, rejected, or unknown all read as "no acceptance to hand back" — a rejected
            // order was never accepted, and the caller learns that from the original submit's error.
            _ => Ok(None),
        }
    }
}

/// Maps a stored status to the `submit`/park result: `Some(Ok)` accepted, `Some(Err)` rejected,
/// `None` still pending (keep waiting).
fn outcome_to_result(status: &OrderStatus) -> Option<Result<OrderAcceptance, PortError>> {
    match status {
        OrderStatus::Pending => None,
        OrderStatus::Reported(StoreOutcome::Accepted(record)) => match record.to_acceptance() {
            Some(acceptance) => Some(Ok(acceptance)),
            None => Some(Err(PortError::internal(
                pos_ports::PortName::OrderIn,
                "the stored acceptance could not be read back",
            ))),
        },
        OrderStatus::Reported(StoreOutcome::Rejected { status, message }) => {
            Some(Err(port_error_from_wire(status, message)))
        }
    }
}

/// Rebuilds a [`PortError`] from a store's reported status/message so the caller sees the same class.
fn port_error_from_wire(status: &str, message: &str) -> PortError {
    let port = pos_ports::PortName::OrderIn;
    let message = message.to_owned();
    match status {
        "invalid_argument" => PortError::invalid_argument(port, message),
        "already_exists" => PortError::already_exists(port, message),
        "resource_exhausted" => PortError::resource_exhausted(port, message),
        "not_found" => PortError::not_found(port, message),
        // The store was never handed it, so nothing was refused: as if it could not be reached.
        ORDER_EXPIRED => PortError::unavailable(port, message),
        // A store that refused for any other reason maps to failed_precondition (a 409) — a refusal
        // is the store's decision, not a server fault.
        _ => PortError::failed_precondition(port, message),
    }
}

/// Mints a ULID (time half from `now_ms`, random half from OS entropy), or
/// [`PortError::unavailable`] if the entropy source failed. `Ulid::from_parts` masks the randomness
/// to the low 80 bits the format defines.
fn mint_ulid(now_ms: i64) -> Result<Ulid, PortError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_error| {
        PortError::unavailable(pos_ports::PortName::OrderIn, "could not read OS entropy")
    })?;
    let ms = u64::try_from(now_ms.max(0)).unwrap_or(0);
    Ok(Ulid::from_parts(ms, u128::from_le_bytes(bytes)))
}

// ---------------------------------------------------------------------------------------------
// The store-facing sync surface: pull + ack
// ---------------------------------------------------------------------------------------------

/// The collaborators the store-facing order routes compose.
struct SyncState<Q, K, C, W> {
    queue: Q,
    keys: K,
    clock: C,
    /// The long-poll hold cap — a field so tests can drive it to zero.
    longpoll_cap: Duration,
    /// The signal this router waits on for an enqueue, and raises on an ack
    /// ([ADR-0062](../../../docs/adr/0062-the-relay-wake.md)).
    wake: W,
    /// What a held request says of the store's configuration (ADR-0376); `None` says nothing.
    news: Option<ConfigNews>,
}

impl<Q: Clone, K: Clone, C: Clone, W: Clone> Clone for SyncState<Q, K, C, W> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            keys: self.keys.clone(),
            clock: self.clock.clone(),
            longpoll_cap: self.longpoll_cap,
            wake: self.wake.clone(),
            news: self.news.clone(),
        }
    }
}

/// Builds the store-facing order sync router: pull pending orders, ack an outcome. Store-initiated
/// and scoped by [`Scope::RelayOrders`]; merged into the app router, so the `CloudApp` generics do not
/// grow. `news` is what a held request tells the store of its configuration.
pub fn orders_sync_router<Q, K, C, W>(
    queue: Q,
    keys: K,
    clock: C,
    wake: W,
    news: ConfigNews,
) -> Router
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    routes(SyncState {
        queue,
        keys,
        clock,
        longpoll_cap: LONGPOLL_CAP,
        wake,
        news: Some(news),
    })
}

/// [`orders_sync_router`] with an explicit long-poll cap (tests pass zero for an immediate answer),
/// and nothing said of the configuration.
pub fn orders_sync_router_with_cap<Q, K, C, W>(
    queue: Q,
    keys: K,
    clock: C,
    wake: W,
    longpoll_cap: Duration,
) -> Router
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    routes(SyncState {
        queue,
        keys,
        clock,
        longpoll_cap,
        wake,
        news: None,
    })
}

/// The two routes over `state`.
fn routes<Q, K, C, W>(state: SyncState<Q, K, C, W>) -> Router
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    Router::new()
        .route(
            "/sync/stores/{store_id}/orders",
            get(pull_orders::<Q, K, C, W>),
        )
        .route(
            "/sync/stores/{store_id}/orders/{queued_id}/ack",
            post(ack_order::<Q, K, C, W>),
        )
        .with_state(state)
}

/// What a store may say with its pull.
#[derive(Debug, Deserialize)]
struct PullQuery {
    /// The configuration version it was last told of (ADR-0376), empty for none. Absent from an older
    /// store.
    #[serde(default)]
    told_config_version_id: Option<String>,
}

impl PullQuery {
    /// What the store was told, or `None` when it does not ask to hear of its configuration.
    #[expect(
        clippy::result_large_err,
        reason = "the refusal is the response itself"
    )]
    fn told(&self) -> Result<Option<config_news::Told>, Response> {
        match self.told_config_version_id.as_deref() {
            None => Ok(None),
            Some("") => Ok(Some(None)),
            Some(id) => parse_ulid_fields([("told_config_version_id", id)])
                .map(|[id]| Some(Some(ConfigVersionId::new(id)))),
        }
    }
}

/// One pending order on the wire, for the pull response.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct PendingOrderDto {
    queued_id: String,
    order: QueuedOrderPayload,
    /// The store was handed this order before and its time has passed since. The store reports the order
    /// it holds under the reference, or a refusal of class `expired`, and makes nothing (ADR-0348). Left
    /// out when it is not so.
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    late: bool,
}

#[utoipa::path(
    get,
    path = "/sync/stores/{store_id}/orders",
    security(("device_credential" = ["relay_orders"])),
    params(
        ("store_id" = String, Path, description = "The store, a ULID. It must be the credential's own"),
        ("told_config_version_id" = Option<String>, Query, description = "The configuration version the store was last told of, a ULID, or empty \
                                      when it was told of none. The request then also ends when the store has \
                                      another. Left out, the request says nothing of the configuration (ADR-0376)"),
    ),
    responses(
        (status = 200, body = [PendingOrderDto], headers(
            ("pos-config-version-id" = String, description = "The store's newest configuration version, or empty when it has none. Sent \
                                      when `told_config_version_id` was"),
        ), description = "The store's pending relayed orders, each with its `queued_id` and the \
                                      `order`. Held open for a bounded wait while there are none, and empty \
                                      if none arrives, or as soon as the store's configuration has a version \
                                      it was not told of"),
        (status = 400, description = "store_id or told_config_version_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No credential, or one the cloud does not accept: one answer for every \
                                      credential problem", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The credential lacks the `relay_orders` scope, or belongs to another \
                                      store", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 429, description = "Too many requests to the store sync surface: `Retry-After` says when \
                                      to try again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The credential store, or the order queue, is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 500, description = "The order queue failed", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "order relay",
)]
/// `GET /sync/stores/{store_id}/orders` — the store pulls its pending batch (bounded long-poll).
async fn pull_orders<Q, K, C, W>(
    State(state): State<SyncState<Q, K, C, W>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Query(query): Query<PullQuery>,
) -> Response
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::RelayOrders) {
        return forbidden.into_response();
    }
    let store_id = match parse_ulid_fields([("store_id", &store_id)]) {
        Ok([store_id]) => StoreId::new(store_id),
        Err(refusal) => return refusal,
    };
    if let Err(forbidden) = require_store(&grant, store_id) {
        return forbidden.into_response();
    }
    let told = match query.told() {
        Ok(told) => told,
        Err(refusal) => return refusal,
    };
    let news = state.news.as_ref().zip(told);

    // Answer immediately if anything is pending; otherwise hold the request open, re-checking, until
    // the cap. The store still initiated the connection — this is its own outbound wait, not a push.
    let deadline = tokio::time::Instant::now() + state.longpoll_cap;
    // Subscribe before the first read: an order enqueued between the read and the wait would
    // otherwise be missed and cost this store a whole fallback interval (ADR-0062).
    let mut parked = state.wake.subscribe_queued(grant.tenant(), store_id);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let look = match news {
            Some((news, told)) => Some(news.look(grant.tenant(), store_id, told).await),
            None => None,
        };
        let pending = state
            .queue
            .pull_pending(grant.tenant(), store_id, PULL_BATCH)
            .await;
        // An order goes at once; a new version alone waits for the store's spacing.
        let to_tell = match (&pending, news, &look) {
            (Ok(pending), Some((news, _)), Some(look)) if pending.is_empty() && look.news => {
                Some(news.wait_to_tell(store_id))
            }
            _ => None,
        };
        match pending {
            Ok(pending)
                if !pending.is_empty()
                    || remaining.is_zero()
                    || to_tell == Some(Duration::ZERO) =>
            {
                let body: Vec<PendingOrderDto> = pending
                    .into_iter()
                    .map(|order| PendingOrderDto {
                        queued_id: order.queued_id.to_string(),
                        order: order.payload,
                        late: order.late,
                    })
                    .collect();
                let mut response = (StatusCode::OK, Json(body)).into_response();
                if let Some(named) = look.and_then(|look| look.named) {
                    response.headers_mut().insert(CONFIG_VERSION_HEADER, named);
                }
                return response;
            }
            Ok(_) => {
                // Wait for the wake or the fallback, whichever lands first, without ever sleeping
                // past the hold cap this request promised the store.
                let _woke = state
                    .wake
                    .wait_queued(
                        parked,
                        FALLBACK_INTERVAL
                            .min(remaining)
                            .min(to_tell.unwrap_or(FALLBACK_INTERVAL)),
                    )
                    .await;
                // Re-subscribe before looping back to the read, never after: an order enqueued
                // between that read and the next wait has to be buffered rather than missed.
                parked = state.wake.subscribe_queued(grant.tenant(), store_id);
            }
            Err(error) => return relay_error(&error),
        }
    }
}

#[utoipa::path(
    post,
    path = "/sync/stores/{store_id}/orders/{queued_id}/ack",
    security(("device_credential" = ["relay_orders"])),
    params(
        ("store_id" = String, Path, description = "The store, a ULID. It must be the credential's own"),
        ("queued_id" = String, Path, description = "The queued order, a ULID"),
    ),
    request_body(
        content = StoreOutcome, description = "The store's `outcome`: `accepted`, with the store's order id, its total and its queue \
                       number where the channel issues one; or `rejected`, with the refusal's `status` and \
                       `message`",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Recorded. A repeated acknowledgement also answers 204"),
        (status = 400, description = "store_id or queued_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No credential, or one the cloud does not accept: one answer for every \
                                      credential problem", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The credential lacks the `relay_orders` scope, or belongs to another \
                                      store", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 429, description = "Too many requests to the store sync surface: `Retry-After` says when \
                                      to try again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The credential store, or the order queue, is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 500, description = "The order queue failed", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "order relay",
)]
/// `POST /sync/stores/{store_id}/orders/{queued_id}/ack` — the store reports an outcome.
async fn ack_order<Q, K, C, W>(
    State(state): State<SyncState<Q, K, C, W>>,
    headers: HeaderMap,
    Path((store_id, queued_id)): Path<(String, String)>,
    Json(outcome): Json<StoreOutcome>,
) -> Response
where
    Q: OrderQueueStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    W: RelayWake + Clone + 'static,
{
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::RelayOrders) {
        return forbidden.into_response();
    }
    let (store_id, queued_id) =
        match parse_ulid_fields([("store_id", &store_id), ("queued_id", &queued_id)]) {
            Ok([store_id, queued_id]) => (StoreId::new(store_id), OrderQueueId::new(queued_id)),
            Err(refusal) => return refusal,
        };
    if let Err(forbidden) = require_store(&grant, store_id) {
        return forbidden.into_response();
    }

    match state
        .queue
        .record_outcome(grant.tenant(), store_id, queued_id, &outcome.kept())
        .await
    {
        // `204` whether or not it updated a pending row: acking an unknown or already-acked id is an
        // idempotent no-op, and telling the store which it was is a needless signal.
        Ok(_updated) => {
            // The write has committed, so the parked `submit` can resolve now rather than on its
            // fallback timer (ADR-0062). Signalled unconditionally: an ack that updated nothing is
            // one whose waiter has already gone, and waking nobody costs nothing.
            state.wake.reported(grant.tenant(), queued_id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => relay_error(&error),
    }
}

/// The tenant a look-up names, and the caller's own idempotency key — the `GET /v1/orders` query.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LookUpQuery {
    pub(crate) store_id: String,
    pub(crate) sales_channel: String,
    pub(crate) external_reference: String,
}

/// Maps a queue [`PortError`] to a response for the store-facing routes.
///
/// This was the **second** hand-written copy of the `ErrorStatus` -> HTTP code map that
/// `ErrorStatus::http_code` owns; `orders.rs` held the first, deleted in the previous slice.
/// Finding it twice is what makes it a pattern rather than an oversight — the shape was being
/// copied from one route module to the next — so both are gone and the map has one home again.
fn relay_error(error: &PortError) -> Response {
    api_error(error.status(), error.to_string())
}

/// Converts a wire look-up query to the typed parts, or the reason it is a `400`.
pub(crate) fn parse_look_up(
    query: &LookUpQuery,
) -> Result<(StoreId, Open<SalesChannel>, ExternalReference), &'static str> {
    let store_id = query
        .store_id
        .parse::<StoreId>()
        .map_err(|_ignored| "store_id must be a ULID")?;
    let sales_channel = Open::<SalesChannel>::parse(&query.sales_channel);
    let external_reference = ExternalReference::parse(&query.external_reference)
        .map_err(|_ignored| "external_reference must be non-empty and at most 128 bytes")?;
    Ok((store_id, sales_channel, external_reference))
}

#[cfg(test)]
mod tests {
    use super::StoreOutcome;

    #[test]
    fn a_refusal_is_kept_at_three_hundred_characters() {
        let refused = StoreOutcome::Rejected {
            status: "invalid_argument".to_owned(),
            message: "ế".repeat(400),
        };
        let expected = StoreOutcome::Rejected {
            status: "invalid_argument".to_owned(),
            message: "ế".repeat(300),
        };
        assert_eq!(refused.kept(), expected);
    }
}
