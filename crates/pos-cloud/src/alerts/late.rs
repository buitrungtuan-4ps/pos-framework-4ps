// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert for events that arrived late
//! ([ADR-0349](../../../../docs/adr/0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md)
//! decision 6).
//!
//! A store sends its events in order, so one whose id is below an id the log holds came after a gap, or
//! from a clock set back. Every reader takes it; the alert tells a person to look at the store. It stays
//! for 24 hours after the last such event and then clears by itself.

use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::TenantId;
use serde_json::json;
use store_postgres::{LateEventsRow, PostgresStore};

use super::model::{AlertKind, FiringAlert};

/// How long after a store's last late event its alert stays, in milliseconds.
pub const STAYS_MS: i64 = 24 * 60 * 60 * 1_000;

/// What a read of the late events returns.
pub type LateFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<LateEventsRow>, String>> + Send + 'a>>;

/// Where the late events are counted: the stores' log heads in `store-postgres`, or a fake.
pub trait LateEvents: Send + Sync + core::fmt::Debug {
    /// The stores with an event that arrived late at or after `since_ms`.
    fn since(&self, since_ms: i64) -> LateFuture<'_>;
}

impl LateEvents for PostgresStore {
    fn since(&self, since_ms: i64) -> LateFuture<'_> {
        Box::pin(async move {
            self.late_events_since(since_ms)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// One alert for each store of `tenants` in `rows`. Pure.
#[must_use]
pub fn arrived_late(tenants: &[TenantId], rows: &[LateEventsRow]) -> Vec<FiringAlert> {
    rows.iter()
        .filter_map(|row| {
            let tenant = tenants
                .iter()
                .copied()
                .find(|tenant| tenant.to_string() == row.tenant_id)?;
            Some(FiringAlert::new(
                AlertKind::EventsArrivedLate,
                Some(tenant),
                row.store_id.as_str(),
                format!(
                    "{} event(s) of the store have arrived out of order",
                    row.late_events
                ),
                json!({
                    "store_id": row.store_id,
                    "late_events": row.late_events,
                    "last_late_ms": row.last_late_ms,
                }),
            ))
        })
        .collect()
}

/// The alerts for `tenants` at `now_ms`, read from `late`. A failed read is logged and raises none.
pub async fn late_alerts(
    late: Option<&dyn LateEvents>,
    tenants: &[TenantId],
    now_ms: i64,
) -> Vec<FiringAlert> {
    let Some(late) = late else {
        return Vec::new();
    };
    match late.since(now_ms.saturating_sub(STAYS_MS)).await {
        Ok(rows) => arrived_late(tenants, &rows),
        Err(error) => {
            tracing::warn!(%error, "could not read the late events; their alert is not evaluated this pass");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;
    use store_postgres::LateEventsRow;

    use super::{LateEvents, LateFuture, STAYS_MS, late_alerts};

    #[derive(Debug)]
    struct One(LateEventsRow);

    impl LateEvents for One {
        fn since(&self, since_ms: i64) -> LateFuture<'_> {
            let rows = (self.0.last_late_ms >= since_ms).then(|| self.0.clone());
            Box::pin(async move { Ok(rows.into_iter().collect()) })
        }
    }

    #[tokio::test]
    async fn a_store_alerts_for_a_day_after_its_last_late_event() {
        let tenant = TenantId::new(Ulid::from_u128(1));
        let other = TenantId::new(Ulid::from_u128(2));
        let late = One(LateEventsRow {
            tenant_id: tenant.to_string(),
            store_id: "s1".to_owned(),
            late_events: 3,
            last_late_ms: 1_000,
        });
        let firing = late_alerts(Some(&late), &[other, tenant], 1_000 + STAYS_MS).await;
        assert_eq!(firing.len(), 1);
        assert_eq!(firing[0].dedup_key, "s1");
        assert_eq!(firing[0].tenant_id, Some(tenant));
        assert_eq!(firing[0].detail["late_events"], 3);
        for (tenants, now_ms) in [(vec![tenant], 1_001 + STAYS_MS), (vec![other], 1_000)] {
            assert!(late_alerts(Some(&late), &tenants, now_ms).await.is_empty());
        }
        assert!(late_alerts(None, &[tenant], 1_000).await.is_empty());
    }
}
