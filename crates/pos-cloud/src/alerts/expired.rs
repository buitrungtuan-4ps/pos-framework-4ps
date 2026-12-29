// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert for vendors' and partners' orders that expired while their store was away
//! ([ADR-0377](../../../../docs/adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)
//! decision 8). It counts the last 24 hours, with the refusals no vendor took in the ten minutes it was
//! tried, and so clears by itself.

use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::TenantId;
use serde_json::json;
use store_postgres::{ExpiredOrdersRow, PostgresOrderQueue};

use super::late::STAYS_MS;
use super::model::{AlertKind, FiringAlert};
use crate::order_refusals::TRIES_FOR;

/// What a count of the expired orders returns.
pub type ExpiredFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<ExpiredOrdersRow>, String>> + Send + 'a>>;

/// Where orders expire: a table in `store-postgres`, or a fake.
pub trait ExpiredOrders: Send + Sync + core::fmt::Debug {
    /// The counts of each store with any at or after `since_ms`.
    fn since(&self, since_ms: i64) -> ExpiredFuture<'_>;
}

impl ExpiredOrders for PostgresOrderQueue {
    fn since(&self, since_ms: i64) -> ExpiredFuture<'_> {
        Box::pin(async move {
            let tried = i64::try_from(TRIES_FOR.as_secs()).unwrap_or(i64::MAX);
            self.expired_since(since_ms, tried)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// The alerts for `tenants` at `now_ms`, one a store. A failed read is logged and raises none.
pub async fn expired_alerts(
    orders: Option<&dyn ExpiredOrders>,
    tenants: &[TenantId],
    now_ms: i64,
) -> Vec<FiringAlert> {
    let Some(orders) = orders else {
        return Vec::new();
    };
    let rows = match orders.since(now_ms.saturating_sub(STAYS_MS)).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "could not count the expired orders; their alert is not evaluated this pass");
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
                AlertKind::OrdersExpired,
                Some(tenant),
                row.store_id.as_str(),
                format!(
                    "in the last 24 hours {} vendor or partner order(s) expired before the store \
                     received them, and {} refusal(s) never reached the vendor",
                    row.expired, row.untold
                ),
                json!({ "store_id": row.store_id, "expired": row.expired, "untold": row.untold }),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;
    use store_postgres::ExpiredOrdersRow;

    use super::{ExpiredFuture, ExpiredOrders, STAYS_MS, expired_alerts};

    /// The counts of one store, whose last order expired at an instant.
    #[derive(Debug)]
    struct One(ExpiredOrdersRow, i64);

    impl ExpiredOrders for One {
        fn since(&self, since_ms: i64) -> ExpiredFuture<'_> {
            let rows = (self.1 >= since_ms).then(|| self.0.clone());
            Box::pin(async move { Ok(rows.into_iter().collect()) })
        }
    }

    #[tokio::test]
    async fn a_store_alerts_for_a_day_with_both_counts() {
        let tenant = TenantId::new(Ulid::from_u128(1));
        let row = ExpiredOrdersRow {
            tenant_id: tenant.to_string(),
            store_id: "s1".to_owned(),
            expired: 3,
            untold: 1,
        };
        let orders = One(row, 1_000);
        let firing = expired_alerts(Some(&orders), &[tenant], 1_000 + STAYS_MS).await;
        assert_eq!(firing.len(), 1);
        assert_eq!(firing[0].dedup_key, "s1");
        assert_eq!(firing[0].detail["expired"], 3);
        assert_eq!(firing[0].detail["untold"], 1);
        let after = expired_alerts(Some(&orders), &[tenant], 1_001 + STAYS_MS).await;
        assert!(after.is_empty());
    }
}
