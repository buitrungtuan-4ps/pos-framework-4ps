// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Whether a store is in contact, for its guests' orders
//! ([ADR-0348](../../../../docs/adr/0348-a-guests-order-is-refused-while-the-store-is-silent-and-an-unhanded-one-expires.md)
//! decision 1): an order nobody at the store can receive is refused, so the guest asks a member of staff.

use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::{StoreId, TenantId};

/// When each store was last in contact: PostgreSQL in the binary.
pub trait StoreContact: Send + Sync + core::fmt::Debug {
    /// The store's last contact by the cloud's clock, in Unix milliseconds; `None` if it never was.
    ///
    /// # Errors
    ///
    /// What went wrong, if it could not be read.
    fn last_seen_ms(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<Option<i64>, String>>;
}

impl StoreContact for store_postgres::PostgresConfigTrees {
    fn last_seen_ms(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<Option<i64>, String>> {
        Box::pin(async move {
            self.last_seen_at(tenant, store)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// A [`StoreContact`] for a composition that keeps none: every store is in contact.
#[derive(Clone, Copy, Debug)]
pub struct AlwaysInContact;

impl StoreContact for AlwaysInContact {
    fn last_seen_ms(
        &self,
        _tenant: TenantId,
        _store: StoreId,
    ) -> BoxFuture<'_, Result<Option<i64>, String>> {
        Box::pin(async { Ok(Some(i64::MAX)) })
    }
}

/// Whether the store was in contact within `offline_after_secs` of `now_ms`, or is never refused for
/// silence (`None`). A contact that cannot be read lets the order through and is logged: refusing every
/// guest because one read failed would be worse.
pub(super) async fn in_contact(
    contact: &dyn StoreContact,
    tenant: TenantId,
    store: StoreId,
    offline_after_secs: Option<u32>,
    now_ms: i64,
) -> bool {
    let Some(limit) = offline_after_secs else {
        return true;
    };
    match contact.last_seen_ms(tenant, store).await {
        Ok(seen) => {
            seen.is_some_and(|seen| now_ms.saturating_sub(seen) <= i64::from(limit) * 1_000)
        }
        Err(error) => {
            tracing::warn!(store = %store, %error, "the store's last contact could not be read");
            true
        }
    }
}
