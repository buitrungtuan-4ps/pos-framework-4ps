// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What staff have done with each guest's QR order, as the cloud learns it from the log
//! ([ADR-0317](../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
//! decision 2), so the guest's page can say it.
//!
//! The relay's queue row says whether the store took the order. What happened next is in the
//! store's log, and reaches the cloud like every event: `sales.order.opened` on the `QR` channel
//! with a table starts a row; `sales.order.confirmed_by_staff`, `sales.order.rejected_by_staff`
//! (with its reason code), `sales.table.merged` (the guest's lines joined the table's order) and
//! `sales.order_line.fired` (the kitchen has it) update it. Nothing is kept for any other order,
//! and nothing about a person: ids and times only.
//!
//! A store ships its log in order, so an order's opening reaches the cloud before anything done to
//! it. An update for an order with no row changes nothing.

use std::collections::HashMap;
use std::sync::Mutex;

use pos_ports::dynamic::BoxFuture;
use pos_proto::SalesChannel;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    EventType, SalesOrderConfirmedByStaff, SalesOrderLineFired, SalesOrderOpened,
    SalesOrderRejectedByStaff, SalesTableMerged,
};
use pos_proto::ids::{OrderId, ReasonCodeId, StoreId, TenantId};

use crate::cloud::IngestObserver;

/// What one event says about a guest's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressStep {
    /// A guest's QR order opened at a table: its row starts.
    Opened,
    /// Staff confirmed it.
    Confirmed,
    /// Staff refused it, for this reason.
    Refused(ReasonCodeId),
    /// Its lines joined the table's order `into`.
    Joined {
        /// The table's order.
        into: OrderId,
    },
    /// A line of this order, or of an order a guest's lines joined, went to the kitchen.
    Fired,
}

/// One step for one order, at the time the store recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressUpdate {
    /// The tenant the registry stamped.
    pub tenant: TenantId,
    /// The store.
    pub store: StoreId,
    /// The order the event names.
    pub order_id: OrderId,
    /// What happened.
    pub step: ProgressStep,
    /// The envelope's `event_time`, in Unix milliseconds.
    pub at_ms: i64,
}

/// A guest order's row: what staff have done with it so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// When staff confirmed it.
    pub confirmed_ms: Option<i64>,
    /// The reason staff refused it for.
    pub refused: Option<ReasonCodeId>,
    /// When a line of it first went to the kitchen.
    pub sent_ms: Option<i64>,
    /// The table's order its lines joined, and when.
    pub joined: Option<(OrderId, i64)>,
    /// When the row last changed, for the retention sweep.
    pub updated_ms: i64,
}

impl Progress {
    /// The row after `step` at `at_ms`. A first confirmation, refusal or send is kept; a later one
    /// changes nothing, so a batch delivered again is harmless.
    #[must_use]
    pub fn after(mut self, step: &ProgressStep, at_ms: i64) -> Self {
        match step {
            ProgressStep::Opened => {}
            ProgressStep::Confirmed => {
                self.confirmed_ms = self.confirmed_ms.or(Some(at_ms));
            }
            ProgressStep::Refused(reason) => {
                self.refused = self.refused.or(Some(*reason));
            }
            ProgressStep::Joined { into } => {
                self.joined = self.joined.or(Some((*into, at_ms)));
            }
            ProgressStep::Fired => {
                self.sent_ms = self.sent_ms.or(Some(at_ms));
            }
        }
        self.updated_ms = self.updated_ms.max(at_ms);
        self
    }
}

/// Where the rows are kept: PostgreSQL in the binary, [`MemoryProgress`] in tests.
pub trait ProgressStore: Send + Sync + core::fmt::Debug {
    /// Applies `updates` in order: an `Opened` starts a row, a `Fired` applies to the order it names
    /// and to every row that joined that order at or before it fired, and every other step applies
    /// to the row of the order it names. An update for an order with no row changes nothing.
    ///
    /// # Errors
    ///
    /// What went wrong, if the rows could not be written; nothing is kept then.
    fn apply<'a>(&'a self, updates: &'a [ProgressUpdate]) -> BoxFuture<'a, Result<(), String>>;

    /// The row of `order_id` at `store`, or `None` when it has none.
    ///
    /// # Errors
    ///
    /// What went wrong, if the rows could not be read.
    fn read(
        &self,
        tenant: TenantId,
        store: StoreId,
        order_id: OrderId,
    ) -> BoxFuture<'_, Result<Option<Progress>, String>>;
}

/// What a batch says about guest orders, in batch order. An event that does not decode is skipped
/// and logged.
#[must_use]
pub fn updates_in(events: &[EventEnvelope<RawPayload>]) -> Vec<ProgressUpdate> {
    events.iter().filter_map(update_of).collect()
}

/// What one event says, if it says anything about a guest order.
fn update_of(event: &EventEnvelope<RawPayload>) -> Option<ProgressUpdate> {
    let kind = event.event_type.as_str();
    let decoded: Result<Option<(OrderId, ProgressStep)>, _> =
        if kind == EventType::SalesOrderOpened.as_str() {
            event.data.decode::<SalesOrderOpened>().map(|opened| {
                (opened.channel.known() == SalesChannel::Qr && opened.table_id.is_some())
                    .then_some((opened.order_id, ProgressStep::Opened))
            })
        } else if kind == EventType::SalesOrderConfirmedByStaff.as_str() {
            event
                .data
                .decode::<SalesOrderConfirmedByStaff>()
                .map(|confirmed| Some((confirmed.order_id, ProgressStep::Confirmed)))
        } else if kind == EventType::SalesOrderRejectedByStaff.as_str() {
            event
                .data
                .decode::<SalesOrderRejectedByStaff>()
                .map(|refused| {
                    Some((
                        refused.order_id,
                        ProgressStep::Refused(refused.reason_code_id),
                    ))
                })
        } else if kind == EventType::SalesTableMerged.as_str() {
            event.data.decode::<SalesTableMerged>().map(|merged| {
                Some((
                    merged.merged_order_id,
                    ProgressStep::Joined {
                        into: merged.target_order_id,
                    },
                ))
            })
        } else if kind == EventType::SalesOrderLineFired.as_str() {
            event
                .data
                .decode::<SalesOrderLineFired>()
                .map(|fired| Some((fired.order_id, ProgressStep::Fired)))
        } else {
            return None;
        };
    match decoded {
        Ok(found) => found.map(|(order_id, step)| ProgressUpdate {
            tenant: event.tenant_id,
            store: event.store_id,
            order_id,
            step,
            at_ms: event.event_time.as_milliseconds_since_epoch(),
        }),
        Err(_undecoded) => {
            tracing::warn!(
                store = %event.store_id,
                event_id = %event.event_id,
                "an order event did not decode; a guest's order status did not take it"
            );
            None
        }
    }
}

/// The [`IngestObserver`] that keeps each guest order's row in a [`ProgressStore`].
#[derive(Debug)]
pub struct ProgressObserver<S> {
    store: S,
}

impl<S> ProgressObserver<S> {
    /// Keeps rows in `store`.
    #[must_use]
    pub const fn new(store: S) -> Self {
        Self { store }
    }
}

impl<S: ProgressStore> IngestObserver for ProgressObserver<S> {
    fn observe<'a>(&'a self, events: &'a [EventEnvelope<RawPayload>]) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let updates = updates_in(events);
            if updates.is_empty() {
                return;
            }
            if let Err(error) = self.store.apply(&updates).await {
                tracing::error!(
                    %error,
                    updates = updates.len(),
                    "guest order progress was not kept; it is kept once the batch is delivered again"
                );
            }
        })
    }
}

/// The most rows [`MemoryProgress`] holds.
pub const MEMORY_ROWS_MAX: usize = 65_536;

/// Rows by tenant, store and order.
type Rows = HashMap<(TenantId, StoreId, OrderId), Progress>;

/// A [`ProgressStore`] in memory, for tests and the on-fakes composition. Holds at most
/// [`MEMORY_ROWS_MAX`] rows; an order opened past that is not kept.
#[derive(Debug, Default)]
pub struct MemoryProgress {
    rows: Mutex<Rows>,
}

impl MemoryProgress {
    /// No rows.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn keep(&self, updates: &[ProgressUpdate]) -> Result<(), String> {
        let mut rows = self
            .rows
            .lock()
            .map_err(|_poisoned| "the progress rows are poisoned".to_owned())?;
        for update in updates {
            let key = (update.tenant, update.store, update.order_id);
            match &update.step {
                ProgressStep::Opened => {
                    if !rows.contains_key(&key) && rows.len() < MEMORY_ROWS_MAX {
                        rows.insert(key, Progress::default().after(&update.step, update.at_ms));
                    }
                }
                ProgressStep::Fired => {
                    for ((tenant, store, order), row) in rows.iter_mut() {
                        let joined_before = row.joined.is_some_and(|(into, at)| {
                            into == update.order_id && at <= update.at_ms
                        });
                        if *tenant == update.tenant
                            && *store == update.store
                            && (*order == update.order_id || joined_before)
                        {
                            *row = row.clone().after(&update.step, update.at_ms);
                        }
                    }
                }
                step => {
                    if let Some(row) = rows.get_mut(&key) {
                        *row = row.clone().after(step, update.at_ms);
                    }
                }
            }
        }
        Ok(())
    }
}

impl ProgressStore for MemoryProgress {
    fn apply<'a>(&'a self, updates: &'a [ProgressUpdate]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.keep(updates) })
    }

    fn read(
        &self,
        tenant: TenantId,
        store: StoreId,
        order_id: OrderId,
    ) -> BoxFuture<'_, Result<Option<Progress>, String>> {
        let found = self
            .rows
            .lock()
            .map_err(|_poisoned| "the progress rows are poisoned".to_owned())
            .map(|rows| rows.get(&(tenant, store, order_id)).cloned());
        Box::pin(async move { found })
    }
}

impl<T: ProgressStore + ?Sized> ProgressStore for std::sync::Arc<T> {
    fn apply<'a>(&'a self, updates: &'a [ProgressUpdate]) -> BoxFuture<'a, Result<(), String>> {
        (**self).apply(updates)
    }

    fn read(
        &self,
        tenant: TenantId,
        store: StoreId,
        order_id: OrderId,
    ) -> BoxFuture<'_, Result<Option<Progress>, String>> {
        (**self).read(tenant, store, order_id)
    }
}

#[cfg(test)]
mod tests;
