// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A void that reaches the cloud before its bill's invoice
//! ([ADR-0349](../../../../docs/adr/0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md)
//! decision 5). The feed reads events in the order they arrive, so it can read a `billing.bill.voided`
//! first. It holds the void, and applies it when it records the invoice. A void of a bill that never
//! had an invoice stays held.
//!
//! A void of an invoice the vendor has not numbered yet
//! ([ADR-0251](../../../../docs/adr/0251-a-vendor-numbered-invoice-waits-for-its-number-and-the-store-learns-it.md)
//! decision 3) is held here too, so the store's other bills go on, and is applied once the number is known.

use std::collections::BTreeMap;
use std::sync::Mutex;

use pos_proto::ids::{StoreId, TenantId};
use store_postgres::HeldVoidRow;

use super::feed::{FeedError, FeedFuture};

/// The held voids: a table in `store-postgres`, or [`InMemoryHeldVoids`] in tests.
pub trait HeldVoids: Send + Sync {
    /// Holds a void. One already held for the bill stays as it is, but for waiting for a number, which
    /// it may start to.
    fn hold(&self, row: HeldVoidRow) -> FeedFuture<'_, ()>;
    /// The void held for a bill, if any.
    fn held(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<HeldVoidRow>>;
    /// The store's voids that waited for the number of their invoice and need not any more, oldest first
    /// and a bounded number at a time. May include one that still waits, which applying leaves held.
    fn numbered(&self, tenant: TenantId, store: StoreId) -> FeedFuture<'_, Vec<HeldVoidRow>>;
    /// Lets go of the void held for a bill, once it is applied.
    fn release(&self, tenant: TenantId, store: StoreId, bill_id: String) -> FeedFuture<'_, ()>;
}

fn text<E: core::fmt::Display>(error: E) -> FeedError {
    error.to_string()
}

impl HeldVoids for store_postgres::PostgresHeldVoids {
    fn hold(&self, row: HeldVoidRow) -> FeedFuture<'_, ()> {
        Box::pin(async move { Self::hold(self, &row).await.map_err(text) })
    }

    fn held(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<HeldVoidRow>> {
        Box::pin(async move {
            Self::held(self, &tenant.to_string(), &store.to_string(), &bill_id)
                .await
                .map_err(text)
        })
    }

    fn numbered(&self, tenant: TenantId, store: StoreId) -> FeedFuture<'_, Vec<HeldVoidRow>> {
        Box::pin(async move {
            Self::numbered(self, &tenant.to_string(), &store.to_string())
                .await
                .map_err(text)
        })
    }

    fn release(&self, tenant: TenantId, store: StoreId, bill_id: String) -> FeedFuture<'_, ()> {
        Box::pin(async move {
            Self::release(self, &tenant.to_string(), &store.to_string(), &bill_id)
                .await
                .map_err(text)
        })
    }
}

/// Held voids in memory, by tenant, store and bill, for tests.
#[derive(Debug, Default)]
pub struct InMemoryHeldVoids {
    rows: Mutex<BTreeMap<(String, String, String), HeldVoidRow>>,
}

impl InMemoryHeldVoids {
    fn with<T>(
        &self,
        apply: impl FnOnce(&mut BTreeMap<(String, String, String), HeldVoidRow>) -> T,
    ) -> Result<T, FeedError> {
        let mut rows = self.rows.lock().map_err(|_| "poisoned".to_owned())?;
        Ok(apply(&mut rows))
    }
}

impl HeldVoids for InMemoryHeldVoids {
    fn hold(&self, row: HeldVoidRow) -> FeedFuture<'_, ()> {
        let done = self.with(|rows| {
            let waits = row.waits_for_number;
            let key = (
                row.tenant_id.clone(),
                row.store_id.clone(),
                row.bill_id.clone(),
            );
            rows.entry(key).or_insert(row).waits_for_number |= waits;
        });
        Box::pin(async move { done })
    }

    fn held(
        &self,
        tenant: TenantId,
        store: StoreId,
        bill_id: String,
    ) -> FeedFuture<'_, Option<HeldVoidRow>> {
        let key = (tenant.to_string(), store.to_string(), bill_id);
        let held = self.with(|rows| rows.get(&key).cloned());
        Box::pin(async move { held })
    }

    fn numbered(&self, tenant: TenantId, store: StoreId) -> FeedFuture<'_, Vec<HeldVoidRow>> {
        let (tenant, store) = (tenant.to_string(), store.to_string());
        let waiting = self.with(|rows| {
            let mut waiting: Vec<HeldVoidRow> = rows
                .values()
                .filter(|row| row.tenant_id == tenant && row.store_id == store)
                .filter(|row| row.waits_for_number)
                .cloned()
                .collect();
            waiting.sort_by_key(|row| row.held_at_ms);
            waiting
        });
        Box::pin(async move { waiting })
    }

    fn release(&self, tenant: TenantId, store: StoreId, bill_id: String) -> FeedFuture<'_, ()> {
        let key = (tenant.to_string(), store.to_string(), bill_id);
        let done = self.with(|rows| {
            rows.remove(&key);
        });
        Box::pin(async move { done })
    }
}
