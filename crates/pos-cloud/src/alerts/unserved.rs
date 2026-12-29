// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert for orders nobody served
//! ([ADR-0367](../../../../docs/adr/0367-a-queued-orders-content-is-dropped-once-the-store-has-answered.md)
//! decision 2): the daily sweep removed them while they still waited for their store. It stays for 24 hours
//! after the sweep and then clears by itself.

use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::TenantId;
use serde_json::json;
use store_postgres::{PostgresOrderQueue, UnservedOrdersRow};

use super::late::STAYS_MS;
use super::model::{AlertKind, FiringAlert};

/// What a read of the unserved orders returns.
pub type UnservedFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<UnservedOrdersRow>, String>> + Send + 'a>>;

/// Where a sweep notes the orders it removed while they waited: a table in `store-postgres`, or a fake.
pub trait UnservedOrders: Send + Sync + core::fmt::Debug {
    /// The stores a sweep noted at or after `since_ms`.
    fn since(&self, since_ms: i64) -> UnservedFuture<'_>;
}

impl UnservedOrders for PostgresOrderQueue {
    fn since(&self, since_ms: i64) -> UnservedFuture<'_> {
        Box::pin(async move {
            self.unserved_since(since_ms)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// The alerts for `tenants` at `now_ms`, one a store. A failed read is logged and raises none.
pub async fn unserved_alerts(
    unserved: Option<&dyn UnservedOrders>,
    tenants: &[TenantId],
    now_ms: i64,
) -> Vec<FiringAlert> {
    let Some(unserved) = unserved else {
        return Vec::new();
    };
    let rows = match unserved.since(now_ms.saturating_sub(STAYS_MS)).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "could not read the unserved orders; their alert is not evaluated this pass");
            return Vec::new();
        }
    };
    rows.iter()
        .filter_map(|row| {
            let tenant = tenants
                .iter()
                .copied()
                .find(|tenant| tenant.to_string() == row.tenant_id)?;
            Some(FiringAlert::new(
                AlertKind::OrdersUnserved,
                Some(tenant),
                row.store_id.as_str(),
                format!(
                    "{} order(s) waited for the store and were never served",
                    row.orders
                ),
                json!({ "store_id": row.store_id, "orders": row.orders, "last_ms": row.last_ms }),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;
    use store_postgres::UnservedOrdersRow;

    use super::{STAYS_MS, UnservedFuture, UnservedOrders, unserved_alerts};

    #[derive(Debug)]
    struct One(UnservedOrdersRow);

    impl UnservedOrders for One {
        fn since(&self, since_ms: i64) -> UnservedFuture<'_> {
            let rows = (self.0.last_ms >= since_ms).then(|| self.0.clone());
            Box::pin(async move { Ok(rows.into_iter().collect()) })
        }
    }

    #[tokio::test]
    async fn a_store_alerts_for_a_day_after_a_sweep_removed_its_waiting_orders() {
        let tenant = TenantId::new(Ulid::from_u128(1));
        let noted = One(UnservedOrdersRow {
            tenant_id: tenant.to_string(),
            store_id: "s1".to_owned(),
            orders: 2,
            last_ms: 1_000,
        });
        let firing = unserved_alerts(Some(&noted), &[tenant], 1_000 + STAYS_MS).await;
        assert_eq!(firing.len(), 1);
        assert_eq!(firing[0].dedup_key, "s1");
        assert_eq!(firing[0].detail["orders"], 2);
        let after = unserved_alerts(Some(&noted), &[tenant], 1_001 + STAYS_MS).await;
        assert!(after.is_empty());
    }
}
