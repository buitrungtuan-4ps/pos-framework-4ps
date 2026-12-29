// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The twenty-four boundaries between the framework and the outside world.
//!
//! Every external system — database, broker, printer, terminal, marketplace, tax
//! authority — is one implementation of one trait defined here. The list is fixed
//! by `docs/adr/0021-corrected-port-list.md` and its amendments —
//! `docs/adr/0053-cloud-sync-port.md` added the seventeenth, `docs/adr/0091-durable-edge-auth-state.md`
//! the eighteenth, `docs/adr/0064-edge-order-in.md` Amendment the nineteenth — `IntakeLedger`,
//! which shipped as a trait its own record called a port and was registered late — and
//! `docs/adr/0107-the-buyer-is-a-subject.md` the twentieth, `SubjectStore`, the place a store keeps
//! personal data so the immutable log never has to, and
//! `docs/adr/0195-the-cloud-wakes-a-store-to-pull-its-config.md` the twenty-first, `StoreWake`, the
//! receive-only wake that tells a store to pull its configuration, and
//! `docs/adr/0217-secrets-are-sealed-under-versioned-tenant-keys.md` the twenty-second, `KeyKeeper`,
//! the cloud's environment key, which wraps tenant keys and nothing else, and
//! `docs/adr/0223-a-weighed-item-is-priced-by-its-weight.md` the twenty-third, `Scale`, the scale
//! beside a till, which reports one stable net weight in grams or why there is none, and
//! `docs/adr/0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md`
//! the twenty-fourth, `RequestLedger`, what each device's request key was used for. A
//! twenty-fifth needs an ADR merged first, and the count here is checkable against `PortName::ALL`.
//!
//! # Shape
//!
//! Ports are small and role-shaped. An adapter that has to write
//! `unimplemented!()` means the port is wrong, not the adapter
//! (`docs/design-principles.md`, interface segregation).
//!
//! Two of the twenty-four are synchronous and are re-exported from `pos-proto`
//! rather than defined here, so that there is exactly one definition of each:
//! `ClockSource` and `IdGenerator`. The other twenty-two are asynchronous,
//! declared with native `async fn` in trait — no procedural macro, no boxing on
//! the happy path. Where a family needs runtime selection between several
//! compiled-in adapters, this crate also carries a hand-written object-safe
//! mirror of that trait. See `docs/adr/0013-async-strategy.md`.
//!
//! # `pos-core` does not depend on this crate
//!
//! That is deliberate and it is what makes "the domain performs no I/O" a
//! property of the dependency graph rather than a lint. Do not add the edge.
//!
//! # Contract tests
//!
//! Each port ships a shared test suite that every implementation must pass; that
//! is what makes "swappable" a verified fact rather than a claim. The suites live
//! in `pos-contract-tests`, which is not subject to this crate's dependency
//! allow-list because it needs an executor.

#![forbid(unsafe_code)]
#![doc(test(attr(deny(warnings))))]

pub mod blob_store;
pub mod cloud_sync;
pub mod config_store;
pub mod delivery;
pub mod device_registry;
pub mod dynamic;
pub mod erp;
pub mod error;
pub mod event_store;
pub mod fiscalization;
pub mod intake_ledger;
pub mod key_keeper;
pub mod key_vault;
pub mod message_link;
pub mod metrics_sink;
pub mod order_in;
pub mod payment;
pub mod printer;
pub mod request_ledger;
pub mod scale;
pub mod shipping;
pub mod signer;
pub mod store_wake;
pub mod subject_store;
pub mod tx;

pub use blob_store::{BlobKey, BlobKeyError, BlobStore};
pub use cloud_sync::{ActivationGrant, CloudSync, SignedArtifact, UpdateReport};
pub use config_store::{ConfigDelta, ConfigDocument, ConfigSnapshot, ConfigStore, ConfigUpdate};
pub use delivery::{BusyMode, DeliveryVendor, PendingDecision, PrepTime, VendorOrderRef};
pub use device_registry::{DeviceRegistry, DeviceSession, PairedDevice, TokenDigest};
pub use dynamic::{
    BoxFuture, DynDeliveryVendor, DynErpSink, DynFiscalization, DynPaymentTerminal,
    DynPrinterDriver,
};
pub use erp::{AccountCode, ErpBatch, ErpLine, ErpPostingRef, ErpSink};
pub use error::{PortError, PortName};
pub use event_store::{
    AppendOutcome, CommittedEvent, EventQuery, EventStore, LogPosition, OutboxPosition,
    OutboxRecord,
};
pub use fiscalization::{
    CorrectionKind, Fiscalization, InvoiceBuyer, InvoiceCorrection, InvoiceLine, InvoiceNumber,
    InvoiceRange, InvoiceRequest, IssuedInvoice, ReconciliationReport,
};
pub use intake_ledger::{IntakeLedger, IntakeRecord};
pub use key_keeper::{KeyKeeper, WrappedKey};
pub use key_vault::{KeyVault, Secret, SecretName};
pub use message_link::{LinkCapacity, MessageLink, PublishOutcome};
pub use metrics_sink::{
    MetricLabel, MetricLabelValue, MetricName, MetricNameError, MetricSample, MetricUnit,
    MetricsSink,
};
pub use order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderAcceptance, OrderIn};
pub use payment::{PaymentAttempt, PaymentReference, PaymentRequest, PaymentTerminal};
pub use printer::{
    CodePage, PrintBlock, PrintDocument, PrintJob, PrinterCapabilities, PrinterConnection,
    PrinterDriver, PrinterStatus, TextStyle,
};
pub use request_ledger::{
    RequestAnswer, RequestFingerprint, RequestKey, RequestLedger, RequestRecord, UsedKey,
};
pub use scale::{Scale, ScaleReading};
pub use shipping::{
    CourierJobRef, DeliveryContact, DeliveryRequest, Shipment, ShipmentUpdate, ShippingDispatch,
};
pub use signer::{KeyId, PublicKey, Signature, Signer};
pub use store_wake::{StoreWake, WakeSignal};
pub use subject_store::{REDACTION, SubjectRecord, SubjectStore};
pub use tx::{Transactional, TxContext};

/// The two synchronous ports, re-exported so the port list has one definition of each rather than
/// two that can drift.
///
/// They are defined in `pos-proto` because `pos-core` needs them and must not depend on this
/// crate — see [ADR-0013](../../../docs/adr/0013-async-strategy.md).
pub use pos_proto::determinism::{ClockSource, IdGenerator};
