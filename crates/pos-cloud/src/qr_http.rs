// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest-facing QR ordering endpoints — `POST /v1/qr/orders`, and `GET /v1/qr/menu`
//! ([`menu`], ADR-0224) for what the guest orders from
//! ([ADR-0057](../../../docs/adr/0057-qr-ordering.md), [ADR-0012](../../../docs/adr/0012-qr-ordering-via-cloud.md)).
//!
//! A guest scanning a printed table code has no API key — the HMAC-signed table token *is* the
//! credential ([`crate::qr`]). This endpoint verifies that token, gathers the guardrail facts the
//! store's config owns, weighs them with the pure [`crate::qr::evaluate`], and on acceptance forwards
//! the submission into the very same [`OrderIn`] intake the keyed `POST /v1/orders` uses — the relay
//! in the binary, a fake in tests. Nothing here re-implements intake; it is a signed, guardrailed
//! on-ramp to it.
//!
//! # Where the facts come from
//!
//! - **token** — verified here, cryptographically binding tenant, store, and table.
//! - **whether the store takes QR orders at all** — QR ordering's one switch, the capability flag
//!   `qr_ordering_enabled` ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//!   decision 5, [`crate::qr_ordering`]), read through the same capability reader the edge uses.
//!   Off unless the store's published version sets it, so a store with no published configuration
//!   takes none. `qr.enabled`, which this read before the switch, follows the switch and is no
//!   longer read here.
//! - **store online, business hours, staff-confirmation default, per-table limit** — the store's
//!   effective config tree (a `qr` node, and `order_relay.enabled` for the store's participation),
//!   read the same forgiving way the relay reads its own config: an absent or malformed value falls
//!   back to a safe default rather than failing the order.
//! - **submissions in window** — a sliding-window counter per table and budget ([`limit`]): in this
//!   process's memory by default, or shared by every replica in PostgreSQL where the deployment
//!   says `[guest_qr] table_limit = "shared"` (ADR-0317 decision 6).

use core::time::Duration;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use axum::routing::{get, post};
use serde::Deserialize;

use pos_ports::order_in::{ExternalReference, InboundOrder, OrderIn};
use pos_proto::determinism::ClockSource;
use pos_proto::error::ErrorStatus;
use pos_proto::ids::{ConfigVersionId, StoreId, TableId, TenantId};
use pos_proto::qr::{PublishedQr, QrBusinessHours};
use pos_proto::wire_enum::Open;
use pos_proto::{SalesChannel, Timestamp};

use crate::config_tree::{CapabilityValidator, ConfigTree, ConfigTreeStore};
use crate::guest_progress::{MemoryProgress, ProgressStore};
use crate::http::api_error;
use crate::orders::{OrderLineRequest, intake_error, order_response, to_inbound_line};
use crate::qr::{
    QrDecision, QrFacts, QrRejection, TableTokenSecret, verify_store_ref, verify_table_token,
};
use crate::sold_out::{MemorySoldOut, SoldOutStore};
use limit::{Budget, ProcessLimits, TableBudget, TableLimiter};

mod cache;
pub mod contact;
pub mod limit;
mod menu;
mod page;
pub mod status;
mod store_page;

pub use cache::DEFAULT_MENU_CACHE_ENTRIES;

/// The most lines one guest order may carry: what the guest page lets a basket hold. The menu
/// answer publishes it as `limits.max_lines` (ADR-0324 decision 3).
const MAX_GUEST_LINES: usize = 30;

/// The most of one item one guest line may carry: what the guest page let a line hold before the
/// menu answer published it as `limits.max_line_quantity` (ADR-0324 decision 3).
const MAX_GUEST_LINE_QUANTITY: i64 = 20;

/// The request header a guest read carries the table token in (ADR-0324 decision 5). The query
/// parameter `table_token` is still read after it, for an open tab of an older page.
const TABLE_TOKEN_HEADER: &str = "pos-table-token";

/// The request header the page at `/qr/` sends on its menu reads, `table`: the code it was opened
/// from is an old one (ADR-0332 decision 3). Not a credential.
const GUEST_ADDRESS_HEADER: &str = "pos-guest-address";

/// The longest reference a guest may send: what is left of the intake's 128 bytes once the token's
/// table (a 26-character ULID) and a `:` are put in front of it.
const MAX_GUEST_REFERENCE_BYTES: usize = 101;

/// The default per-table submission ceiling in the rate-limit window, when config does not say.
const DEFAULT_PER_TABLE_LIMIT: u32 = 10;
/// The default rate-limit window, in seconds, when config does not say.
const DEFAULT_WINDOW_SECS: u64 = 60;

/// A guest's QR submission. The store, table, and tenant are **not** on the wire — they come from the
/// verified token, so a guest cannot name a table that is not theirs. The channel is always QR.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct QrOrderRequest {
    /// The HMAC-signed table token printed in the QR code.
    table_token: String,
    /// The guest session's idempotency reference (the app mints one per basket), at most 101 bytes.
    /// The intake receives it with the token's table and a `:` in front.
    external_reference: String,
    /// The requested lines, the same shape `/v1/orders` accepts.
    lines: Vec<OrderLineRequest>,
    /// When the guest placed it, epoch milliseconds.
    placed_at_ms: i64,
}

/// A store's optional business-hours window, in a fixed minute offset from UTC.
#[derive(Debug, Clone, Copy)]
struct BusinessHours {
    open_hour: u8,
    close_hour: u8,
    offset_minutes: i64,
}

/// The per-store QR guardrail settings, read from the store's effective config.
struct QrConfig {
    /// QR ordering's switch ([`crate::qr_ordering::switch_of`]).
    enabled: bool,
    /// The store takes relayed orders: the published switch. Whether it can be reached is
    /// [`contact::in_contact`]'s.
    store_online: bool,
    /// How long the store may be silent before it is taken to be offline; `None` for ever.
    offline_after_secs: Option<u32>,
    /// `None` means the store has configured no hours, i.e. always open.
    business_hours: Option<BusinessHours>,
    staff_confirmation_required: bool,
    per_table_limit: u32,
    window: Duration,
}

impl Default for QrConfig {
    fn default() -> Self {
        Self {
            // The switch's declared default: a store whose published version does not turn QR
            // ordering on takes no QR order.
            enabled: false,
            store_online: true,
            offline_after_secs: PublishedQr::default().offline_after_secs(),
            business_hours: None,
            // On by default — ADR-0057: a guest order waits for a member of staff unless the store
            // has explicitly turned that off.
            staff_confirmation_required: true,
            per_table_limit: DEFAULT_PER_TABLE_LIMIT,
            window: Duration::from_secs(DEFAULT_WINDOW_SECS),
        }
    }
}

impl QrConfig {
    /// Whether the store is open at `now_ms`. No configured window means always open.
    fn within_business_hours(&self, now_ms: i64) -> bool {
        self.business_hours.is_none_or(|hours| {
            is_open_at(
                current_hour(now_ms, hours.offset_minutes),
                hours.open_hour,
                hours.close_hour,
            )
        })
    }
}

/// The collaborators the QR endpoint composes: the signing secret, the [`OrderIn`] it forwards
/// accepted orders to, the config tree the guardrails read, a clock, and what the guest routes read
/// beside it (the table counters among them).
struct QrState<X, T, C> {
    secret: TableTokenSecret,
    /// The secret before the last rotation and until when it is accepted (ADR-0280 rule 3).
    previous: Option<PreviousTableSecret>,
    intake: X,
    config_trees: T,
    clock: C,
    /// What the guest routes read beside the config tree.
    services: GuestServices,
    /// Built menus, bounded by [`GuestServices::menu_cache_entries`] (ADR-0316 decision 3).
    menu_cache: Arc<cache::MenuCache>,
    /// Drawn menu documents, bounded as the menus are (ADR-0330 decision 5).
    page_cache: Arc<cache::MenuCache<cache::PageKey>>,
    /// The order status streams this replica holds (ADR-0317 decision 5).
    stream_slots: Arc<status::StreamSlots>,
}

/// What the guest routes read beside the store's configuration
/// ([ADR-0316](../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)).
#[derive(Clone, Debug)]
pub struct GuestServices {
    /// What each store's till has sold out ([`crate::sold_out`]), the same set the ingest
    /// observer writes.
    pub sold_out: Arc<dyn SoldOutStore>,
    /// How many built menus this replica keeps: `[guest_qr] menu_cache_entries` in `cloud.toml`.
    pub menu_cache_entries: usize,
    /// Each table's order and read counters ([`limit`]): this process's, or every replica's.
    pub table_limits: Arc<dyn TableLimiter>,
    /// The relay's rows, for a guest order's status ([`status`]).
    pub relay: Arc<dyn status::RelayLookup>,
    /// What staff did with each guest order ([`crate::guest_progress`]).
    pub progress: Arc<dyn ProgressStore>,
    /// How many order status streams this replica holds in all: `[guest_qr] status_streams_max`.
    pub status_streams_max: usize,
    /// When each table's code was last opened at the old address, which the console's QR sheet
    /// reads ([`crate::old_codes`], ADR-0332 decision 3).
    pub old_addresses: Arc<crate::old_codes::OldAddresses>,
    /// When each store was last in contact ([`contact`], ADR-0348 decision 1).
    pub contact: Arc<dyn contact::StoreContact>,
}

impl GuestServices {
    /// Whether the store can take a guest's order now: its switch is on and it is in contact.
    async fn reachable(
        &self,
        config: &QrConfig,
        tenant: TenantId,
        store: StoreId,
        now_ms: i64,
    ) -> bool {
        config.store_online
            && contact::in_contact(
                self.contact.as_ref(),
                tenant,
                store,
                config.offline_after_secs,
                now_ms,
            )
            .await
    }
}

impl Default for GuestServices {
    /// Everything in memory: what a test, and a composition without a database, wants.
    fn default() -> Self {
        Self {
            sold_out: Arc::new(MemorySoldOut::new()),
            menu_cache_entries: DEFAULT_MENU_CACHE_ENTRIES,
            table_limits: Arc::new(ProcessLimits::new()),
            relay: Arc::new(status::NoRelay),
            progress: Arc::new(MemoryProgress::new()),
            status_streams_max: status::DEFAULT_STATUS_STREAMS_MAX,
            old_addresses: Arc::default(),
            contact: Arc::new(contact::AlwaysInContact),
        }
    }
}

impl<X: Clone, T: Clone, C: Clone> Clone for QrState<X, T, C> {
    fn clone(&self) -> Self {
        Self {
            secret: self.secret.clone(),
            previous: self.previous.clone(),
            intake: self.intake.clone(),
            config_trees: self.config_trees.clone(),
            clock: self.clock.clone(),
            services: self.services.clone(),
            menu_cache: self.menu_cache.clone(),
            page_cache: self.page_cache.clone(),
            stream_slots: self.stream_slots.clone(),
        }
    }
}

impl<X, T, C: ClockSource> QrState<X, T, C> {
    /// Verifies `token` under the current secret, then under the previous one while its overlap
    /// runs. The error is the current secret's, so a caller learns nothing about the old one.
    fn verify(&self, token: &str) -> Result<crate::qr::TableRef, crate::qr::QrTokenError> {
        let current = verify_table_token(&self.secret, token);
        match (&current, &self.previous) {
            (Err(_), Some(previous))
                if self.clock.now().as_milliseconds_since_epoch() < previous.until_time =>
            {
                verify_table_token(&previous.secret, token).or(current)
            }
            _ => current,
        }
    }

    /// Verifies a store address's reference as [`Self::verify`] verifies a token: the current
    /// secret, then the previous one while its overlap runs (ADR-0330 decision 1).
    fn verify_store(&self, store_ref: &str) -> Option<(TenantId, StoreId)> {
        let current = verify_store_ref(&self.secret, store_ref);
        match (&current, &self.previous) {
            (Err(_), Some(previous))
                if self.clock.now().as_milliseconds_since_epoch() < previous.until_time =>
            {
                verify_store_ref(&previous.secret, store_ref).or(current)
            }
            _ => current,
        }
        .ok()
    }
}

/// Builds the guest QR sub-router: `POST /v1/qr/orders`, `GET /v1/qr/menu` and the guest page at
/// `/qr/` ([`page`]). Carries its own state and is merged into the
/// app router (the same shape the other sub-routers take), so the `CloudApp` generics do not grow.
pub fn qr_router<X, T, C>(secret: TableTokenSecret, intake: X, config_trees: T, clock: C) -> Router
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    qr_router_rotating(secret, None, intake, config_trees, clock)
}

/// The table-token secret before a rotation, accepted for verification until `until_time`
/// (Unix milliseconds), never used to mint
/// ([ADR-0280](../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)).
#[derive(Clone, Debug)]
pub struct PreviousTableSecret {
    /// The old secret.
    pub secret: TableTokenSecret,
    /// When the overlap ends.
    pub until_time: i64,
}

impl PreviousTableSecret {
    /// The previous secret `cloud.toml` names, when it also names when the overlap ends.
    #[must_use]
    pub fn from_config(config: &crate::CloudConfig) -> Option<Self> {
        config
            .table_token_secret_previous
            .clone()
            .zip(config.table_token_secret_previous_until_time)
            .map(|(previous, until_time)| Self {
                secret: TableTokenSecret::new(previous),
                until_time,
            })
    }
}

/// [`qr_router`] while a rotation's overlap runs: a token signed under `previous` verifies until
/// its `until_time`, so codes already on the tables keep working while new ones are printed.
pub fn qr_router_rotating<X, T, C>(
    secret: TableTokenSecret,
    previous: Option<PreviousTableSecret>,
    intake: X,
    config_trees: T,
    clock: C,
) -> Router
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    qr_router_serving(
        secret,
        previous,
        intake,
        config_trees,
        clock,
        GuestServices::default(),
    )
}

/// [`qr_router_rotating`] over the given [`GuestServices`]: the shipped composition, whose
/// sold-out set is the one ingest keeps in PostgreSQL.
pub fn qr_router_serving<X, T, C>(
    secret: TableTokenSecret,
    previous: Option<PreviousTableSecret>,
    intake: X,
    config_trees: T,
    clock: C,
    services: GuestServices,
) -> Router
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/v1/qr/orders", post(submit_qr_order::<X, T, C>))
        .route("/v1/qr/menu", get(menu::read_qr_menu::<X, T, C>))
        .route(
            "/v1/qr/order_status",
            get(status::read_order_status::<X, T, C>),
        )
        .route(
            "/v1/qr/order_status/stream",
            get(status::stream_order_status::<X, T, C>),
        )
        .route(
            "/qr/s/{store_ref}/",
            get(store_page::read_store_page::<X, T, C>),
        )
        .merge(page::routes())
        .with_state(QrState {
            secret,
            previous,
            intake,
            config_trees,
            clock,
            menu_cache: Arc::new(cache::MenuCache::new(services.menu_cache_entries)),
            page_cache: Arc::new(cache::MenuCache::new(services.menu_cache_entries)),
            stream_slots: Arc::new(status::StreamSlots::new(services.status_streams_max)),
            services,
        })
}

/// `POST /v1/qr/orders` — verify the table token, weigh the guardrails, and on acceptance forward to
/// the intake as a QR-channel order for the token's table.
async fn submit_qr_order<X, T, C>(
    State(state): State<QrState<X, T, C>>,
    Json(request): Json<QrOrderRequest>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    // The token is the credential: an unverifiable one is refused before anything else is read, and
    // the reason is the same generic "untrusted table" the guardrail reports — no oracle for which of
    // malformed/forged/wrong-store it was.
    let Ok(table) = state.verify(&request.table_token) else {
        return rejection_response(QrRejection::UntrustedTable);
    };

    let config = qr_config_for(&state.config_trees, table.tenant_id, table.store_id).await;
    if !config.enabled {
        // A `404`, not a `403`: a guest scanning a code for a store that has QR ordering switched
        // off learns only that there is nothing here, which is what the store wants them to see.
        return api_error(
            ErrorStatus::NotFound,
            "QR ordering is not enabled for this store",
        );
    }

    let now_ms = state.clock.now().as_milliseconds_since_epoch();
    let budget = table_budget(&table, Budget::Orders);
    let limits = &state.services.table_limits;
    let submissions_in_window = limits.count(&budget, now_ms, config.window).await;

    let facts = QrFacts {
        token_valid: true,
        store_online: state
            .services
            .reachable(&config, table.tenant_id, table.store_id, now_ms)
            .await,
        within_business_hours: config.within_business_hours(now_ms),
        submissions_in_window,
        per_table_limit: config.per_table_limit,
        staff_confirmation_required: config.staff_confirmation_required,
    };

    match crate::qr::evaluate(&facts) {
        QrDecision::Reject(reason) => rejection_response(reason),
        QrDecision::Accept { .. } => {
            let order = match to_inbound_qr_order(&request, table.store_id, table.table_id) {
                Ok(order) => order,
                // No `details`: `to_inbound_qr_order` returns a bare `&'static str` shared with
                // `POST /v1/orders` and the relay, so naming a field here would mean changing a
                // converter with three callers. The sibling at `orders.rs` already answers the
                // envelope with the same strings; this site was the last one that did not.
                Err(reason) => {
                    return api_error(ErrorStatus::InvalidArgument, reason);
                }
            };
            // Count this submission only once it has passed every guardrail, so a rejected attempt
            // does not consume the table's budget.
            limits.record(&budget, now_ms, config.window).await;
            match state.intake.submit(&order).await {
                Ok(acceptance) => order_response(&acceptance),
                Err(error) => intake_error(&error),
            }
        }
    }
}

/// The budget `budget` of the token's table.
const fn table_budget(table: &crate::qr::TableRef, budget: Budget) -> TableBudget {
    TableBudget {
        tenant: table.tenant_id,
        store: table.store_id,
        table: table.table_id,
        budget,
    }
}

/// Maps a QR request to an [`InboundOrder`] for the token's store and table, forced to the QR channel.
fn to_inbound_qr_order(
    request: &QrOrderRequest,
    store_id: StoreId,
    table_id: TableId,
) -> Result<InboundOrder, &'static str> {
    // The intake is idempotent on the reference within the store and channel, so the token's table
    // is put in front of the guest's: a reference sent from another table is another order, never
    // that table's answer (phase 9 security review, finding G4).
    if request.external_reference.is_empty()
        || request.external_reference.len() > MAX_GUEST_REFERENCE_BYTES
    {
        return Err("external_reference must be non-empty and at most 101 bytes");
    }
    let external_reference =
        ExternalReference::parse(&format!("{table_id}:{}", request.external_reference))
            .map_err(|_ignored| "external_reference must be non-empty and at most 101 bytes")?;
    let placed_at = Timestamp::from_milliseconds_since_epoch(request.placed_at_ms)
        .map_err(|_ignored| "placed_at_ms is out of range")?;
    // A guest's order is untrusted input: bounded and shaped before it reaches the intake.
    if request.lines.is_empty() || request.lines.len() > MAX_GUEST_LINES {
        return Err("a guest's order carries 1 to 30 lines");
    }
    let mut lines = Vec::with_capacity(request.lines.len());
    for line in &request.lines {
        line.guest_shaped()?;
        let line = to_inbound_line(line)?;
        if line.quantity.as_milli() > MAX_GUEST_LINE_QUANTITY.saturating_mul(1_000) {
            return Err("a guest's line carries 1 to 20 of an item");
        }
        lines.push(line);
    }
    Ok(InboundOrder {
        external_reference,
        sales_channel: Open::from_known(SalesChannel::Qr),
        store_id,
        table_id: Some(table_id),
        subject_id: None,
        vendor_id: None,
        lines,
        placed_at,
    })
}

/// Reads QR ordering's switch, the `qr` guardrail node and `order_relay.enabled` (the store's
/// participation) from a store's effective config, tolerating any shape: an absent tree or field
/// falls back to the default, and for the switch that is off.
async fn qr_config_for<T: ConfigTreeStore>(
    config_trees: &T,
    tenant: TenantId,
    store_id: StoreId,
) -> QrConfig {
    store_effective(config_trees, tenant, store_id)
        .await
        .as_ref()
        .map_or_else(QrConfig::default, qr_config_from)
}

/// A store's effective configuration document, or `None` when it has none or it cannot be read.
async fn store_effective<T: ConfigTreeStore>(
    config_trees: &T,
    tenant: TenantId,
    store_id: StoreId,
) -> Option<serde_json::Value> {
    store_published(config_trees, tenant, store_id).await.1
}

/// [`store_effective`] with the published version it is, for a cache keyed by it.
async fn store_published<T: ConfigTreeStore>(
    config_trees: &T,
    tenant: TenantId,
    store_id: StoreId,
) -> (Option<ConfigVersionId>, Option<serde_json::Value>) {
    let Ok(Some(state)) = config_trees
        .load(tenant, store_id)
        .await
        .map(crate::http::strip_tree_version)
    else {
        return (None, None);
    };
    let tree = ConfigTree::from_state(store_id, CapabilityValidator, state);
    (tree.current_version(), tree.current_effective().cloned())
}

/// The table token a guest read carries: the `pos-table-token` header first, then the deprecated
/// `table_token` query parameter (ADR-0324 decision 5). Neither reads as an empty token, which
/// does not verify.
fn table_token<'a>(headers: &'a HeaderMap, query: Option<&'a str>) -> &'a str {
    headers
        .get(TABLE_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
        .or(query)
        .unwrap_or_default()
}

/// `response` marked as depending on the table token's header, so a cache never hands one table's
/// answer to a request carrying another token at the same URL (ADR-0324 decision 5).
fn varies_on_token(mut response: Response) -> Response {
    response
        .headers_mut()
        .append(header::VARY, HeaderValue::from_static(TABLE_TOKEN_HEADER));
    response
}

/// A guest read let through the guardrails: the token's table and the store's published document.
struct Admitted {
    table: crate::qr::TableRef,
    version: Option<ConfigVersionId>,
    effective: Option<serde_json::Value>,
}

/// The guardrails every guest read passes, as a send does — the token, QR ordering's switch, the
/// store online, its hours — and the table's read budget, `qr.guest_reads_per_window` in its rate
/// window, on a counter apart from orders (ADR-0316 decision 5). A read let through is counted.
async fn admit_read<X, T, C>(state: &QrState<X, T, C>, token: &str) -> Result<Admitted, Response>
where
    T: ConfigTreeStore,
    C: ClockSource,
{
    let Ok(table) = state.verify(token) else {
        return Err(rejection_response(QrRejection::UntrustedTable));
    };
    let (version, effective) =
        store_published(&state.config_trees, table.tenant_id, table.store_id).await;
    let config = effective
        .as_ref()
        .map_or_else(QrConfig::default, qr_config_from);
    if !config.enabled {
        return Err(api_error(
            ErrorStatus::NotFound,
            "QR ordering is not enabled for this store",
        ));
    }
    let now_ms = state.clock.now().as_milliseconds_since_epoch();
    let budget = table_budget(&table, Budget::Reads);
    let limits = &state.services.table_limits;
    let facts = QrFacts {
        token_valid: true,
        store_online: state
            .services
            .reachable(&config, table.tenant_id, table.store_id, now_ms)
            .await,
        within_business_hours: config.within_business_hours(now_ms),
        submissions_in_window: limits.count(&budget, now_ms, config.window).await,
        per_table_limit: menu::qr_node(effective.as_ref()).guest_reads_per_window(),
        staff_confirmation_required: config.staff_confirmation_required,
    };
    if let QrDecision::Reject(reason) = crate::qr::evaluate(&facts) {
        return Err(rejection_response(reason));
    }
    limits.record(&budget, now_ms, config.window).await;
    Ok(Admitted {
        table,
        version,
        effective,
    })
}

/// [`qr_config_for`]'s reading of a store's effective document.
fn qr_config_from(effective: &serde_json::Value) -> QrConfig {
    let default = QrConfig::default();
    // Field by field, as the edge reads the same node ([`PublishedQr::guardrails`]): a field that is
    // absent or malformed falls back to its default, and takes no other field down.
    let qr = effective
        .get(PublishedQr::NODE)
        .and_then(PublishedQr::guardrails)
        .unwrap_or_default();
    let store_online = effective
        .get("order_relay")
        .and_then(|relay| relay.get("enabled"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(default.store_online);
    QrConfig {
        enabled: crate::qr_ordering::switch_of(effective),
        store_online,
        offline_after_secs: qr.offline_after_secs(),
        business_hours: qr.business_hours.and_then(business_hours),
        staff_confirmation_required: qr
            .staff_confirmation_required
            .unwrap_or(default.staff_confirmation_required),
        per_table_limit: qr.per_table_limit.unwrap_or(default.per_table_limit),
        window: qr
            .rate_window_secs
            .map_or(default.window, Duration::from_secs),
    }
}

/// The window a node's `qr.business_hours` sets, or `None` (always open) for an hour past 23, which
/// the console refuses to write, rather than refusing every order. An hour the node does not carry
/// as a whole number is no hours already ([`QrBusinessHours`]), and an absent offset is UTC.
fn business_hours(hours: QrBusinessHours) -> Option<BusinessHours> {
    if hours.open_hour > 23 || hours.close_hour > 23 {
        return None;
    }
    Some(BusinessHours {
        open_hour: hours.open_hour,
        close_hour: hours.close_hour,
        offset_minutes: hours.tz_offset_minutes.unwrap_or(0),
    })
}

/// The hour-of-day (0–23) at `now_ms` in a fixed minute offset from UTC.
fn current_hour(now_ms: i64, offset_minutes: i64) -> u8 {
    let local_ms = now_ms.saturating_add(offset_minutes.saturating_mul(60_000));
    let day_ms = local_ms.rem_euclid(86_400_000);
    u8::try_from(day_ms / 3_600_000).unwrap_or(0)
}

/// Whether `hour` falls in the `[open, close)` window, handling the overnight wrap. `open == close`
/// reads as always open.
fn is_open_at(hour: u8, open: u8, close: u8) -> bool {
    if open == close {
        return true;
    }
    if open < close {
        hour >= open && hour < close
    } else {
        hour >= open || hour < close
    }
}

/// Maps a [`QrRejection`] to the guest-facing envelope and reason.
///
/// One `match` for all four rejections, so the guest page has one shape to render whatever went
/// wrong. The messages stay guest-facing prose — a diner reads these, not an integrator — and the
/// `status` beside them is what the page branches on, which is the split the envelope exists to
/// make: the wording can be softened or translated without breaking the page.
///
/// No `details`: none of the four is about a field the guest filled in. An untrusted table code
/// carries no field-level reason on purpose — it is the one arm where naming what was wrong with
/// the code would help someone guessing at codes.
fn rejection_response(reason: QrRejection) -> Response {
    let (status, message) = match reason {
        QrRejection::UntrustedTable => (
            ErrorStatus::PermissionDenied,
            "the table code is not recognised",
        ),
        QrRejection::StoreOffline => (
            ErrorStatus::Unavailable,
            "the store is offline; please ask a member of staff",
        ),
        QrRejection::OutsideBusinessHours => (
            ErrorStatus::FailedPrecondition,
            "the store is closed right now",
        ),
        QrRejection::RateLimited => (
            ErrorStatus::ResourceExhausted,
            "too many orders from this table; please wait a moment",
        ),
    };
    api_error(status, message)
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_PER_TABLE_LIMIT, DEFAULT_WINDOW_SECS, current_hour, is_open_at, qr_config_from,
    };
    use serde_json::{Value, json};

    /// The guardrails as the guest intake read them field by field before the `qr` node had a type
    /// in `pos-proto`: the reference the typed reading is held to below.
    fn read_before(qr: Option<&Value>) -> (Option<(u8, u8, i64)>, bool, u32, u64) {
        let hours = (|| {
            let hours = qr?.get("business_hours")?;
            let open_hour = u8::try_from(hours.get("open_hour")?.as_u64()?).ok()?;
            let close_hour = u8::try_from(hours.get("close_hour")?.as_u64()?).ok()?;
            if open_hour > 23 || close_hour > 23 {
                return None;
            }
            let offset = hours.get("tz_offset_minutes").and_then(Value::as_i64);
            Some((open_hour, close_hour, offset.unwrap_or(0)))
        })();
        let field = |key: &str| qr.and_then(|node| node.get(key));
        (
            hours,
            field("staff_confirmation_required")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            field("per_table_limit")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(DEFAULT_PER_TABLE_LIMIT),
            field("rate_window_secs")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_WINDOW_SECS),
        )
    }

    #[test]
    fn the_typed_reading_of_the_guardrails_is_the_field_by_field_one() {
        let nodes = [
            json!({
                "enabled": true,
                "staff_confirmation_required": false,
                "per_table_limit": 5,
                "rate_window_secs": 300,
                "business_hours": { "open_hour": 10, "close_hour": 22, "tz_offset_minutes": 420 },
                "table_order": "TABLE_ORDER_JOIN"
            }),
            json!({ "staff_confirmation_required": "no", "per_table_limit": -1, "table_order": 7 }),
            json!({ "per_table_limit": 5_000_000_000_u64, "rate_window_secs": 2.5 }),
            json!({ "business_hours": { "open_hour": 24, "close_hour": 2 } }),
            json!({ "business_hours": { "open_hour": 22, "close_hour": 2, "tz_offset_minutes": "x" } }),
            json!({ "business_hours": { "open_hour": "9", "close_hour": 17 } }),
            json!({ "business_hours": [9, 17] }),
            json!({}),
            json!([false, 1]),
            json!(null),
        ];
        for node in nodes {
            let config = qr_config_from(&json!({ "qr": node }));
            let read = (
                config
                    .business_hours
                    .map(|hours| (hours.open_hour, hours.close_hour, hours.offset_minutes)),
                config.staff_confirmation_required,
                config.per_table_limit,
                config.window.as_secs(),
            );
            assert_eq!(read, read_before(Some(&node)), "{node}");
        }
        let unpublished = qr_config_from(&json!({}));
        assert_eq!(
            (
                unpublished.staff_confirmation_required,
                unpublished.per_table_limit,
                unpublished.window.as_secs(),
            ),
            (true, DEFAULT_PER_TABLE_LIMIT, DEFAULT_WINDOW_SECS)
        );
        assert!(unpublished.business_hours.is_none());
    }

    #[test]
    fn a_same_day_window_is_open_only_within_it() {
        // 09:00–17:00
        assert!(!is_open_at(8, 9, 17));
        assert!(is_open_at(9, 9, 17));
        assert!(is_open_at(16, 9, 17));
        assert!(!is_open_at(17, 9, 17), "close is exclusive");
    }

    #[test]
    fn an_overnight_window_wraps_past_midnight() {
        // 18:00–02:00
        assert!(is_open_at(18, 18, 2));
        assert!(is_open_at(23, 18, 2));
        assert!(is_open_at(1, 18, 2));
        assert!(!is_open_at(2, 18, 2), "close is exclusive");
        assert!(!is_open_at(12, 18, 2));
    }

    #[test]
    fn equal_open_and_close_is_always_open() {
        for hour in 0..24 {
            assert!(is_open_at(hour, 0, 0));
        }
    }

    #[test]
    fn the_hour_is_computed_in_the_offset() {
        // 1970-01-01T00:00:00Z is hour 0 UTC; +7h offset makes it hour 7.
        assert_eq!(current_hour(0, 0), 0);
        assert_eq!(current_hour(0, 7 * 60), 7);
        // A negative offset wraps into the previous day.
        assert_eq!(current_hour(0, -60), 23);
    }
}
