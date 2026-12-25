// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What each store's till has sold out, as the cloud learns it from the log
//! ([ADR-0316](../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
//! decision 1), for the guest's QR menu.
//!
//! A member of staff who 86es a dish writes `inventory.item.sold_out` in the store's transaction,
//! and `inventory.item.restored` when it comes back. Both reach the cloud through the outbox like
//! every event. [`SoldOutObserver`] keeps the latest of the two per store and item in a
//! [`SoldOutStore`] — a PostgreSQL table in the binary, so every replica reads the same set — and
//! the menu read asks it which items to mark. Nothing here is a new event or a protocol change.
//!
//! # Which mark wins
//!
//! The last one the store wrote: by the envelope's `chain_seq` (the store's own log position)
//! where both marks carry one, then by `event_time`, then by `event_id`. A batch delivered again,
//! or a late batch from a store that was offline, never undoes a newer mark.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use pos_ports::dynamic::BoxFuture;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{EventType, InventoryItemRestored, InventoryItemSoldOut};
use pos_proto::ids::{MenuItemId, StoreId, TenantId};

use crate::cloud::IngestObserver;

/// One store's mark on one item, with the key that orders it against another mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoldOutMark {
    /// The tenant the registry stamped on the event.
    pub tenant: TenantId,
    /// The store whose till marked it.
    pub store: StoreId,
    /// The item.
    pub menu_item_id: MenuItemId,
    /// Whether it is now sold out (`false` is a restore).
    pub sold_out: bool,
    /// The order the store wrote it in.
    pub order: MarkOrder,
}

/// What orders two marks for one item: the store's log position, then the time, then the id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkOrder {
    /// The envelope's `chain_seq`, or `None` for a record written before the chain.
    pub chain_seq: Option<u64>,
    /// The envelope's `event_time`, in Unix milliseconds.
    pub event_time_ms: i64,
    /// The envelope's `event_id`, as text.
    pub event_id: String,
}

/// Where the marks are kept: PostgreSQL in the binary, [`MemorySoldOut`] in tests.
pub trait SoldOutStore: Send + Sync + core::fmt::Debug {
    /// Keeps each mark that is newer than the one held for its store and item, in one call.
    ///
    /// # Errors
    ///
    /// What went wrong, if the store could not be written; nothing is kept then.
    fn record<'a>(&'a self, marks: &'a [SoldOutMark]) -> BoxFuture<'a, Result<(), String>>;

    /// The items `store`'s till has sold out now.
    ///
    /// # Errors
    ///
    /// What went wrong, if the store could not be read.
    fn sold_out(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<BTreeSet<MenuItemId>, String>>;
}

/// The marks one batch carries, in batch order. An event that does not decode is skipped and
/// logged: a corrupt row is not a mark.
#[must_use]
pub fn marks_in(events: &[EventEnvelope<RawPayload>]) -> Vec<SoldOutMark> {
    let mut marks = Vec::new();
    for event in events {
        let kind = event.event_type.as_str();
        let decoded = if kind == EventType::InventoryItemSoldOut.as_str() {
            event
                .data
                .decode::<InventoryItemSoldOut>()
                .map(|mark| (mark.menu_item_id, true))
        } else if kind == EventType::InventoryItemRestored.as_str() {
            event
                .data
                .decode::<InventoryItemRestored>()
                .map(|mark| (mark.menu_item_id, false))
        } else {
            continue;
        };
        let Ok((menu_item_id, sold_out)) = decoded else {
            tracing::warn!(
                store = %event.store_id,
                event_id = %event.event_id,
                "a sold-out mark did not decode; the guest menu did not take it"
            );
            continue;
        };
        marks.push(SoldOutMark {
            tenant: event.tenant_id,
            store: event.store_id,
            menu_item_id,
            sold_out,
            order: MarkOrder {
                chain_seq: event.chain.as_ref().map(|link| link.seq),
                event_time_ms: event.event_time.as_milliseconds_since_epoch(),
                event_id: event.event_id.to_string(),
            },
        });
    }
    marks
}

/// The [`IngestObserver`] that keeps each store's sold-out marks in a [`SoldOutStore`].
#[derive(Debug)]
pub struct SoldOutObserver<S> {
    store: S,
}

impl<S> SoldOutObserver<S> {
    /// Keeps marks in `store`.
    #[must_use]
    pub const fn new(store: S) -> Self {
        Self { store }
    }
}

impl<S: SoldOutStore> IngestObserver for SoldOutObserver<S> {
    fn observe<'a>(&'a self, events: &'a [EventEnvelope<RawPayload>]) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let marks = marks_in(events);
            if marks.is_empty() {
                return;
            }
            if let Err(error) = self.store.record(&marks).await {
                tracing::error!(
                    %error,
                    marks = marks.len(),
                    "sold-out marks were not kept; the guest menu shows them once the batch is \
                     delivered again"
                );
            }
        })
    }
}

/// The most marks [`MemorySoldOut`] holds.
pub const MEMORY_MARKS_MAX: usize = 65_536;

/// Keyed marks: the newest held for each store and item.
type Marks = HashMap<(TenantId, StoreId, MenuItemId), (bool, MarkOrder)>;

/// A [`SoldOutStore`] in memory, for tests and the on-fakes composition. Holds at most
/// [`MEMORY_MARKS_MAX`] marks; a mark for a new item past that is refused.
#[derive(Debug, Default)]
pub struct MemorySoldOut {
    marks: Mutex<Marks>,
}

impl MemorySoldOut {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn keep(&self, marks: &[SoldOutMark]) -> Result<(), String> {
        let mut held = self
            .marks
            .lock()
            .map_err(|_poisoned| "the sold-out marks are poisoned".to_owned())?;
        for mark in marks {
            let key = (mark.tenant, mark.store, mark.menu_item_id);
            if !held.contains_key(&key) && held.len() >= MEMORY_MARKS_MAX {
                return Err("the sold-out marks are full".to_owned());
            }
            let newer = held
                .get(&key)
                .is_none_or(|(_, order)| newer_than(&mark.order, order));
            if newer {
                held.insert(key, (mark.sold_out, mark.order.clone()));
            }
        }
        Ok(())
    }

    fn read(&self, tenant: TenantId, store: StoreId) -> Result<BTreeSet<MenuItemId>, String> {
        let held = self
            .marks
            .lock()
            .map_err(|_poisoned| "the sold-out marks are poisoned".to_owned())?;
        Ok(held
            .iter()
            .filter(|((t, s, _), (sold_out, _))| *t == tenant && *s == store && *sold_out)
            .map(|((_, _, item), _)| *item)
            .collect())
    }
}

/// Whether `offered` was written after `held`: by log position where both have one, else by time
/// and then id, as the module's docs say.
#[must_use]
pub fn newer_than(offered: &MarkOrder, held: &MarkOrder) -> bool {
    match (offered.chain_seq, held.chain_seq) {
        (Some(a), Some(b)) if a != b => a > b,
        _ => (offered.event_time_ms, &offered.event_id) > (held.event_time_ms, &held.event_id),
    }
}

impl SoldOutStore for MemorySoldOut {
    fn record<'a>(&'a self, marks: &'a [SoldOutMark]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.keep(marks) })
    }

    fn sold_out(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<BTreeSet<MenuItemId>, String>> {
        Box::pin(async move { self.read(tenant, store) })
    }
}

impl<T: SoldOutStore + ?Sized> SoldOutStore for std::sync::Arc<T> {
    fn record<'a>(&'a self, marks: &'a [SoldOutMark]) -> BoxFuture<'a, Result<(), String>> {
        (**self).record(marks)
    }

    fn sold_out(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<BTreeSet<MenuItemId>, String>> {
        (**self).sold_out(tenant, store)
    }
}

#[cfg(test)]
mod tests;
