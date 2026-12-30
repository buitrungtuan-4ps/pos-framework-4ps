// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The job that expires queued orders their store was not handed in time
//! ([ADR-0377](../../../docs/adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)).
//!
//! A pull and a read expire the overdue orders they meet (ADR-0348 decision 3). Nobody reads a vendor's
//! order while its store is away, so each minute this expires the rest. The rows decide: an order is handed
//! over or expired, never both, whoever comes first.

use core::future::Future;
use core::time::Duration;

use pos_proto::determinism::ClockSource;

/// How often the job runs, and so how late past its time an order may expire.
pub const INTERVAL: Duration = Duration::from_secs(60);

/// How many orders one statement expires.
pub const PAGE: u32 = 500;

/// The most pages one pass takes, so a pass ends however many orders a long outage left.
const PAGES: u32 = 40;

/// Where the queued orders are.
pub trait OverdueOrders: Send + Sync {
    /// Expires up to `limit` overdue orders no store was handed, and answers how many.
    fn expire(&self, limit: u32) -> impl Future<Output = Result<u64, String>> + Send;
}

impl OverdueOrders for store_postgres::PostgresOrderQueue {
    async fn expire(&self, limit: u32) -> Result<u64, String> {
        self.expire_overdue(i64::from(limit))
            .await
            .map_err(|error| error.to_string())
    }
}

/// Expires every overdue order, a page at a time, and answers how many.
///
/// # Errors
///
/// What the store answered, when it could not be reached. The pages before it stand.
pub async fn expire_all<Q: OverdueOrders>(orders: &Q) -> Result<u64, String> {
    let mut expired = 0;
    for _page in 0..PAGES {
        let page = orders.expire(PAGE).await?;
        expired += page;
        if page < u64::from(PAGE) {
            break;
        }
    }
    Ok(expired)
}

/// Runs a pass every [`INTERVAL`] until `shutdown`, recording each tick's health.
pub async fn run<Q, C, H>(orders: Q, clock: C, health: H, shutdown: impl Future<Output = ()>)
where
    Q: OverdueOrders,
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    loop {
        let expired = expire_all(&orders).await;
        match &expired {
            Ok(0) => {}
            Ok(orders) => tracing::info!(orders, "expired queued orders no store was handed"),
            Err(error) => {
                tracing::error!(%error, "expiring queued orders failed; the next pass tries again");
            }
        }
        let detail = crate::health::tick_detail(
            expired.is_ok(),
            INTERVAL.as_secs(),
            serde_json::json!({ "expired": expired.unwrap_or(0) }),
        );
        if let Err(error) = health
            .record_tick(crate::health::ORDER_EXPIRY, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording the order expiry's health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = tokio::time::sleep(INTERVAL) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{OverdueOrders, PAGE, expire_all};

    /// So many overdue orders, and how often it was asked.
    struct Overdue(AtomicU64, AtomicU64);

    impl OverdueOrders for Overdue {
        async fn expire(&self, limit: u32) -> Result<u64, String> {
            self.1.fetch_add(1, Ordering::Relaxed);
            let page = self.0.load(Ordering::Relaxed).min(u64::from(limit));
            self.0.fetch_sub(page, Ordering::Relaxed);
            Ok(page)
        }
    }

    #[tokio::test]
    async fn a_pass_reads_pages_until_nothing_is_overdue() {
        for (overdue, asked) in [(0, 1), (3, 1), (u64::from(PAGE) + 3, 2)] {
            let orders = Overdue(AtomicU64::new(overdue), AtomicU64::new(0));
            assert_eq!(expire_all(&orders).await, Ok(overdue));
            assert_eq!(orders.1.load(Ordering::Relaxed), asked);
        }
    }
}
