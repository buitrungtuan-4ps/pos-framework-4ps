// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `pos_edge` — the store binary's library half.
//!
//! This crate is the thin application layer [ADR-0013](../../../docs/adr/0013-async-strategy.md)
//! calls for: it owns the async runtime, the HTTP surface and the transaction, and it composes the
//! synchronous [`pos_core`] domain with whatever adapters the fork selected. It serves the operator
//! UI to every device on the store LAN, applies each decision inside one transaction
//! ([`app`]), and fans the result out over a WebSocket.
//!
//! The [`main`](../pos_edge/index.html) entry point is deliberately tiny; everything testable lives
//! here so the HTTP surface can be exercised without binding a socket (see `tests/http.rs`).
//!
//! # What lives where
//!
//! - [`config`] — the edge's configuration, loaded from disk; [`active_config`] holds the running
//!   configuration with its last-known-good.
//! - [`telemetry`] — the `tracing` subscriber, which records identifiers and counts but **never PII**
//!   ([`pos_proto::pii`]).
//! - [`fanout`] — the store-LAN fan-out: one committed change broadcast to every device under 50 ms
//!   ([ADR-0018](../../../docs/adr/0018-http-websocket-stack.md)).
//! - [`app`] — the application layer: every command, loaded, decided, applied and published.
//! - [`http`] — the axum router: the health probe, the embedded UI, the `/ws` WebSocket, and the
//!   `/api/*` domain routes, one file per area.
//! - [`activation`] — the first-boot device activation flow and the boot gate: a generic sub-router
//!   composing [`CloudSync`](pos_ports::CloudSync) and [`KeyVault`](pos_ports::KeyVault), merged into
//!   the app once its concrete adapters are selected
//!   ([ADR-0050](../../../docs/adr/0050-activation-code-exchange.md)).
//! - [`server`] — binds the listener and serves with graceful shutdown.

#![forbid(unsafe_code)]
#![doc(test(attr(deny(warnings))))]

pub mod activation;
pub mod active_config;
pub mod admission_events;
pub mod backup;
pub mod backup_client;
pub mod claim;
pub mod cloud_http;
pub mod cloud_roots;
pub mod config;
pub mod config_changes;
pub mod config_client;
pub mod countries;
pub mod delivery_answers;
pub mod delivery_slips;
#[cfg(feature = "demo-fixtures")]
pub mod demo;
pub mod device_revocations;
pub mod discovery;
pub mod disk;
pub mod drain_status;
pub mod error;
pub mod event_publish;
pub mod grid_client;
pub mod heartbeat_client;
pub mod held_request;
pub mod http;
pub mod installer;
pub mod invoice_loop;
pub mod log_compare;
pub mod note_loop;
pub mod order_in;
pub mod origins;
pub mod ota;
pub mod ota_client;
pub mod ota_state;
pub mod outbox_report;
pub mod pairing;
pub mod relay_client;
pub mod retention;
pub mod server;
pub mod setup;
pub mod state;
pub mod state_access;
pub mod store_lan;
pub mod telemetry;
pub mod trusted_keys;
mod vault;
pub mod version;

// Moved into pos-edge-app (ADR-0170 decision 4); re-exported under their old paths, so
// `crate::app`, `pos_edge::auth` and the rest resolve as before.
pub use pos_edge_app::{
    app, auth, clock, durable_auth, fanout, idgen, labels, lease_state, line_notes, queue, receipt,
    sntp, sync_status,
};
// Moved into pos-edge-printing, and re-exported the same way.
pub use pos_edge_printing::{paper_labels, print_agent, print_queue, print_wake, printing};

pub use activation::{activation_router, boot_standing};
pub use active_config::{ActiveConfig, ConfigRejected};
pub use app::{
    AppError, Approval, BillCheckView, BillView, CashMovement, ClosedDrawers, CombinedReport,
    CounterOrderOpened, DrawerFigures, DrawerView, DrawersView, EVENT_LOG_DAYS, Edge, EdgeSession,
    FiredLine, InboundOrderOpened, LineDraft, LineView, MAX_SETTLED_LISTED, OrderLineChoice,
    ReceiptCopy, ReceiptLine, RoleIds, SettledBillView, SettledVoidView, ShiftView, StaffAuth,
    StaffRoster, StoreIdentity, TableView, TillScope, TransferView,
};
pub use auth::{
    Admission, DEFAULT_SIGN_IN_IDLE_TIMEOUT, Lockout, LockoutPolicy, SessionSettingsSource,
    Sessions, SignIn, has_gone_idle,
};
pub use backup::{ArchiveError, ArchiveKey};
pub use clock::SystemClock;
pub use config::EdgeConfig;
pub use discovery::{Advertiser, NoopAdvertiser};
pub use error::EdgeError;
pub use event_publish::EventPublisher;
pub use fanout::{Fanout, ServerMessage};
pub use idgen::EdgeIdGenerator;
pub use installer::{SELF_TEST_FLAG, SystemdInstaller, binary_directory};
pub use lease_state::{
    CurrentStanding, HeldLease, InMemoryLease, LeaseAuthority, LeaseWatch, StoreLease,
};
pub use order_in::EdgeOrderIn;
pub use ota::{InstallError, OtaUpdater, UpdateError, UpdateInstaller, UpdateOutcome, UpdatePlan};
pub use ota_client::{
    BootConfirmation, BootStanding, NoUpdateLayout, OTA_POLL_INTERVAL, OtaClient, RestartRequest,
    TickOutcome, confirm_boot,
};
pub use ota_state::{InMemoryOtaState, OtaStateAuthority, device_state};
pub use pairing::{Code, DeviceToken, Pairing};
pub use queue::{InMemoryQueueNumbers, QueueNumberAuthority};
pub use receipt::{InMemoryReceipts, ReceiptAuthority};
pub use relay_client::{RelayClient, RelayTransport, RelayTransportError};
pub use server::{
    Composed, ServeOutcome, compose, serve, serve_until, shutdown_signal, system_device_id,
};
pub use sntp::{Drift, assess as assess_drift};
pub use state::{AppState, BuildInfo};
pub use trusted_keys::{TRUSTED_KEYS_VAR, TrustedKeyError, trusted_keys};
pub use version::{VERSION, released, tag};
