// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest QR read models over their `store-postgres` tables
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)):
//! kept out of `persistence.rs`, which is at its size baseline.

use std::collections::BTreeSet;

use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::{MenuItemId, StoreId, TenantId};
use store_postgres::{PostgresQrGuest, SoldOutMarkRow};

use crate::sold_out::{SoldOutMark, SoldOutStore};

impl SoldOutStore for PostgresQrGuest {
    fn record<'a>(&'a self, marks: &'a [SoldOutMark]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let rows: Vec<SoldOutMarkRow> = marks
                .iter()
                .map(|mark| SoldOutMarkRow {
                    tenant_id: mark.tenant.to_string(),
                    store_id: mark.store.to_string(),
                    menu_item_id: mark.menu_item_id.to_string(),
                    sold_out: mark.sold_out,
                    // A position past `i64::MAX` is not one a store reaches; it would read as the
                    // newest, which is what it would be.
                    chain_seq: mark
                        .order
                        .chain_seq
                        .map(|seq| i64::try_from(seq).unwrap_or(i64::MAX)),
                    event_time_ms: mark.order.event_time_ms,
                    event_id: mark.order.event_id.clone(),
                })
                .collect();
            self.record_sold_out(&rows)
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn sold_out(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<BTreeSet<MenuItemId>, String>> {
        Box::pin(async move {
            let ids = self
                .sold_out_items(&tenant.to_string(), &store.to_string())
                .await
                .map_err(|error| error.to_string())?;
            // A row whose id does not parse was not written by this code; it marks nothing.
            Ok(ids.iter().filter_map(|id| id.parse().ok()).collect())
        })
    }
}
