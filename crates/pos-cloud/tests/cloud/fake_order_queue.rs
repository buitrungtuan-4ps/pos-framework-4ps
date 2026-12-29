// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! An order queue in memory, for the relay's tests.

use std::sync::{Arc, Mutex};

use pos_cloud::relay::{
    OrderQueueId, OrderQueueStore, OrderRecord, OrderStatus, PendingOrder, QueuedOrderPayload,
    StoreOutcome,
};
use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};

/// One queued order the fake holds.
#[derive(Clone)]
pub(crate) struct QueueEntry {
    pub(crate) tenant: String,
    pub(crate) queued_id: OrderQueueId,
    pub(crate) payload: QueuedOrderPayload,
    pub(crate) status: OrderStatus,
    pub(crate) expires_after_secs: Option<u32>,
}

/// An in-memory [`OrderQueueStore`]. Clones share one store, so the relay's `submit` and the
/// store-facing pull/ack see the same queue.
#[derive(Clone, Default)]
pub(crate) struct FakeOrderQueue {
    pub(crate) entries: Arc<Mutex<Vec<QueueEntry>>>,
    /// The refusals a vendor was told in the answer to its webhook.
    pub(crate) told: Arc<Mutex<Vec<OrderQueueId>>>,
}

impl FakeOrderQueue {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

impl OrderQueueStore for FakeOrderQueue {
    async fn enqueue(
        &self,
        tenant: TenantId,
        queued_id: OrderQueueId,
        payload: &QueuedOrderPayload,
        expires_after_secs: Option<u32>,
    ) -> Result<OrderRecord, PortError> {
        let mut entries = self.entries.lock().expect("queue lock");
        let tenant = tenant.to_string();
        if let Some(found) = entries.iter().find(|entry| {
            entry.tenant == tenant
                && entry.payload.store_id == payload.store_id
                && entry.payload.sales_channel == payload.sales_channel
                && entry.payload.external_reference == payload.external_reference
        }) {
            return Ok(OrderRecord {
                queued_id: found.queued_id,
                status: found.status.clone(),
            });
        }
        entries.push(QueueEntry {
            tenant,
            queued_id,
            payload: payload.clone(),
            status: OrderStatus::Pending,
            expires_after_secs,
        });
        Ok(OrderRecord {
            queued_id,
            status: OrderStatus::Pending,
        })
    }

    async fn outcome(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        sales_channel: &str,
        external_reference: &str,
    ) -> Result<Option<OrderRecord>, PortError> {
        let entries = self.entries.lock().expect("queue lock");
        let tenant = tenant.to_string();
        let store = store_id.to_string();
        Ok(entries
            .iter()
            .find(|entry| {
                entry.tenant == tenant
                    && entry.payload.store_id == store
                    && entry.payload.sales_channel == sales_channel
                    && entry.payload.external_reference == external_reference
            })
            .map(|entry| OrderRecord {
                queued_id: entry.queued_id,
                status: entry.status.clone(),
            }))
    }

    async fn pull_pending(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        limit: u32,
    ) -> Result<Vec<PendingOrder>, PortError> {
        let entries = self.entries.lock().expect("queue lock");
        let tenant = tenant.to_string();
        let store = store_id.to_string();
        let cap = usize::try_from(limit).unwrap_or(usize::MAX);
        Ok(entries
            .iter()
            .filter(|entry| {
                entry.tenant == tenant
                    && entry.payload.store_id == store
                    && matches!(entry.status, OrderStatus::Pending)
            })
            .take(cap)
            .map(|entry| PendingOrder {
                queued_id: entry.queued_id,
                payload: entry.payload.clone(),
                late: false,
            })
            .collect())
    }

    async fn record_outcome(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        queued_id: OrderQueueId,
        outcome: &StoreOutcome,
    ) -> Result<bool, PortError> {
        let mut entries = self.entries.lock().expect("queue lock");
        let tenant = tenant.to_string();
        let store = store_id.to_string();
        if let Some(entry) = entries.iter_mut().find(|entry| {
            entry.tenant == tenant
                && entry.payload.store_id == store
                && entry.queued_id == queued_id
                && matches!(entry.status, OrderStatus::Pending)
        }) {
            entry.status = OrderStatus::Reported(outcome.clone());
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn refusal_told(
        &self,
        _tenant: TenantId,
        queued_id: OrderQueueId,
    ) -> Result<(), PortError> {
        self.told.lock().expect("told lock").push(queued_id);
        Ok(())
    }
}
