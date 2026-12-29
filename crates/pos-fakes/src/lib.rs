// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! In-memory implementations of all twenty-four ports (`pos_ports::PortName::ALL`).
//!
//! # What this crate is for
//!
//! Two things, and the second is the important one.
//!
//! It lets `pos-core`'s suite run with no database, no network and no hardware, which is what makes
//! it finish in milliseconds.
//!
//! And it is the first implementation to pass every contract suite. `docs/architecture.md` §5 says
//! the suites are what make *swappable* a verified fact — but there is a circularity in that claim
//! if the fakes are exempt: the domain suite runs against the fakes, so a fake that disagrees with
//! the real store makes every domain test a test of the wrong thing. So these are held to exactly
//! the same suites as `store-sqlite` will be. `tests/contract.rs` runs all twenty-four.
//!
//! # Fixed capacities, on purpose
//!
//! `docs/capacity-and-reliability.md` describes back-pressure as the mechanism that keeps the
//! system bounded, and back-pressure is not testable against an unbounded fake. So the queues here
//! have limits and return
//! [`RESOURCE_EXHAUSTED`](pos_ports::PortError::resource_exhausted) at them — which also means the
//! contract cases that check back-pressure are checking something real.
//!
//! The one queue with no count limit is the event store's outbox, and that is the real store's
//! behaviour rather than an exemption from it: a deep outbox is a store that has been offline for a
//! while, and it keeps selling ([ADR-0137](../../../docs/adr/0137-a-deep-outbox-warns-and-never-refuses.md)).
//! A fake that refused would hold every edge test to a rule the field does not have.
//!
//! # Not a mock
//!
//! Nothing here records calls for a test to assert on, and there is no `expect_called_once`. A fake
//! is a working implementation with a simpler substrate; a mock is a recording of an interaction.
//! The distinction matters because the suites assert on *behaviour*, and behaviour is what a mock
//! cannot provide.

#![forbid(unsafe_code)]
#![doc(test(attr(deny(warnings))))]

pub mod determinism;
pub mod devices;
pub mod executor;
pub mod harness;
pub mod infra;
pub mod scale;
pub mod store;
pub mod vendors;
pub mod wake;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use determinism::{FakeClock, FakeIdGenerator};
pub use devices::{FakePaymentTerminal, FakePrinter};
pub use executor::run_ready;
pub use infra::{
    FakeBlobStore, FakeCloudSync, FakeDeviceRegistry, FakeKeyKeeper, FakeKeyVault, FakeLink,
    FakeMetricsSink, FakeSigner,
};
pub use scale::FakeScale;
pub use store::{FakeStore, FakeTx};
pub use vendors::{FakeDeliveryVendor, FakeErp, FakeFiscal, FakeIntake, FakeShipping};
pub use wake::FakeStoreWake;

/// Locks a mutex, recovering from poisoning instead of panicking.
///
/// A mutex is poisoned when a thread panicked while holding it. Every caller here would then
/// `unwrap` and panic in turn — but `unwrap_used` and `panic` are denied across this workspace, and
/// more to the point a panicking cascade turns one failed test into an unreadable run. Recovering
/// the guard keeps the data (which is still structurally sound; only the invariant the panicking
/// thread was mid-way through establishing is suspect) and lets the original failure be the one
/// reported.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A request key no other request of this process has (ADR-0354), for a test that posts to a store server.
#[must_use]
pub fn fresh_request_key() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("test-request-{next:08}")
}
