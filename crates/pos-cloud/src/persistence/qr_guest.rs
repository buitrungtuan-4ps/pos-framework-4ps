// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest QR read models over their `store-postgres` tables
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)):
//! kept out of `persistence.rs`, which is at its size baseline.

use std::collections::BTreeSet;

use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::OrderId;
use pos_proto::ids::{MenuItemId, StoreId, TenantId};
use store_postgres::{
    PostgresQrGuest, ProgressStepKind, ProgressStepRow, SoldOutMarkRow, TableCountKey,
};

use crate::guest_progress::{Progress, ProgressStep, ProgressStore, ProgressUpdate};

use crate::qr_http::limit::{TableBudget, WindowCounterStore, WindowCounts};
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

impl WindowCounterStore for PostgresQrGuest {
    fn read<'a>(
        &'a self,
        key: &'a TableBudget,
    ) -> BoxFuture<'a, Result<Option<WindowCounts>, String>> {
        Box::pin(async move {
            let (tenant, store, table) = ids_of(key);
            let row = self
                .table_count(&count_key(key, &tenant, &store, &table))
                .await
                .map_err(|error| error.to_string())?;
            Ok(row.map(|row| WindowCounts {
                window_ms: row.window_ms,
                current_start_ms: row.current_start_ms,
                current: u32::try_from(row.current_count).unwrap_or(0),
                previous: u32::try_from(row.previous_count).unwrap_or(0),
            }))
        })
    }

    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window_ms: i64,
        limit: u32,
    ) -> BoxFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            let (tenant, store, table) = ids_of(key);
            self.take_table_count(
                &count_key(key, &tenant, &store, &table),
                now_ms,
                window_ms,
                limit,
            )
            .await
            .map_err(|error| error.to_string())
        })
    }
}

/// The key's ids as the table keeps them.
fn ids_of(key: &TableBudget) -> (String, String, String) {
    (
        key.tenant.to_string(),
        key.store.to_string(),
        key.table.to_string(),
    )
}

/// The adapter's key over those ids.
fn count_key<'a>(
    key: &TableBudget,
    tenant: &'a str,
    store: &'a str,
    table: &'a str,
) -> TableCountKey<'a> {
    TableCountKey {
        tenant_id: tenant,
        store_id: store,
        table_id: table,
        budget: key.budget.as_str(),
    }
}

impl ProgressStore for PostgresQrGuest {
    fn apply<'a>(&'a self, updates: &'a [ProgressUpdate]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let steps: Vec<ProgressStepRow> = updates
                .iter()
                .map(|update| ProgressStepRow {
                    tenant_id: update.tenant.to_string(),
                    store_id: update.store.to_string(),
                    order_id: update.order_id.to_string(),
                    step: match &update.step {
                        ProgressStep::Opened => ProgressStepKind::Opened,
                        ProgressStep::Confirmed => ProgressStepKind::Confirmed,
                        ProgressStep::Refused(reason) => {
                            ProgressStepKind::Refused(reason.to_string())
                        }
                        ProgressStep::Joined { into } => ProgressStepKind::Joined(into.to_string()),
                        ProgressStep::Fired => ProgressStepKind::Fired,
                    },
                    at_ms: update.at_ms,
                })
                .collect();
            self.apply_progress(&steps)
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn read(
        &self,
        tenant: TenantId,
        store: StoreId,
        order_id: OrderId,
    ) -> BoxFuture<'_, Result<Option<Progress>, String>> {
        Box::pin(async move {
            let row = self
                .progress(
                    &tenant.to_string(),
                    &store.to_string(),
                    &order_id.to_string(),
                )
                .await
                .map_err(|error| error.to_string())?;
            // An id that does not parse was not written by this code; it reads as absent.
            Ok(row.map(|row| Progress {
                confirmed_ms: row.confirmed_ms,
                refused: row.refused_reason.and_then(|id| id.parse().ok()),
                sent_ms: row.sent_ms,
                joined: row
                    .joined_order_id
                    .and_then(|id| id.parse().ok())
                    .zip(row.joined_ms),
                updated_ms: row.updated_ms,
            }))
        })
    }
}
