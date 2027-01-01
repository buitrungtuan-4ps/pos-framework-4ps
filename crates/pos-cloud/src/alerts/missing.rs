// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alerts of the daily comparison
//! ([ADR-0381](../../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)): events the
//! cloud lost and the store can no longer send again (decision 6), which stands while a day is short that
//! nobody has acknowledged, and events the store did send again (decision 5), which its reports count once
//! ([ADR-0384](../../../../docs/adr/0384-a-report-counts-an-event-once-by-its-id.md)).

use core::future::Future;
use core::pin::Pin;
use std::collections::BTreeMap;

use pos_proto::ids::TenantId;
use serde_json::json;
use store_postgres::{PostgresStore, StoreGapsRow, StoreResentRow};

use super::model::{AlertKind, FiringAlert};
use super::store::{AlertRecord, AlertStore, AlertStoreError};

/// How far back a comparison that sent events again raises its alert, in milliseconds. The evaluator sees one
/// within a pass and the alert then stays, so this only has to outlast a stop. It is no longer than closed
/// alerts are kept at the least (`operational_retention_days`), so what a person closed is not raised again.
const RESENT_WITHIN_MS: i64 = 7 * 24 * 60 * 60 * 1_000;

/// The detail field with the time of the newest comparison the alert covers.
const LAST_RAN: &str = "last_ran_at_ms";

/// What a call of [`MissingEvents`] returns.
pub type MissingFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// What a person says of the days a store's alert named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapsAcknowledged {
    /// The tenant.
    pub tenant: TenantId,
    /// The store, as the alert names it.
    pub store_id: String,
    /// When the alert was last seen: a day noticed later was not on it.
    pub noticed_until_ms: i64,
    /// Why the days stay as they are.
    pub reason: String,
    /// When.
    pub now_ms: i64,
}

/// What the comparisons left behind: tables in `store-postgres`, or a fake.
pub trait MissingEvents: Send + Sync + core::fmt::Debug {
    /// The stores with a day short of events that nobody has acknowledged.
    fn stores(&self) -> MissingFuture<'_, Vec<StoreGapsRow>>;
    /// The comparisons since `since_ms` that sent events again, oldest first.
    fn resent_since(&self, since_ms: i64) -> MissingFuture<'_, Vec<StoreResentRow>>;
    /// Acknowledges a store's days, which are kept and raise the alert no more; answers how many.
    fn acknowledge(&self, said: GapsAcknowledged) -> MissingFuture<'_, u64>;
}

impl MissingEvents for PostgresStore {
    fn stores(&self) -> MissingFuture<'_, Vec<StoreGapsRow>> {
        Box::pin(async move {
            self.stores_with_day_gaps()
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn resent_since(&self, since_ms: i64) -> MissingFuture<'_, Vec<StoreResentRow>> {
        Box::pin(async move {
            self.events_resent_since(since_ms)
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn acknowledge(&self, said: GapsAcknowledged) -> MissingFuture<'_, u64> {
        Box::pin(async move {
            self.acknowledge_day_gaps(
                &said.tenant.to_string(),
                &said.store_id,
                said.noticed_until_ms,
                &said.reason,
                said.now_ms,
            )
            .await
            .map_err(|error| error.to_string())
        })
    }
}

/// The alerts for `tenants`, one a store. A failed read is logged and raises none.
pub async fn missing_alerts(
    missing: Option<&dyn MissingEvents>,
    tenants: &[TenantId],
) -> Vec<FiringAlert> {
    let Some(missing) = missing else {
        return Vec::new();
    };
    let rows = match missing.stores().await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "could not read the days short of events; their alert is not evaluated this pass");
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
                AlertKind::EventsMissing,
                Some(tenant),
                row.store_id.as_str(),
                format!(
                    "the cloud is short of {} event(s) of the store over {} business day(s), {} to {}, \
                     and the store cannot send them again",
                    row.missing, row.days, row.first_day, row.last_day
                ),
                json!({
                    "store_id": row.store_id,
                    "days": row.days,
                    "first_day": row.first_day,
                    "last_day": row.last_day,
                    "missing": row.missing,
                }),
            ))
        })
        .collect()
}

/// One alert for each store of `tenants` that sent events again since a person last closed its alert. A
/// failed read of the comparisons is logged and raises none.
///
/// # Errors
///
/// [`AlertStoreError`] if the closed alerts could not be read.
pub async fn resent_alerts<S: AlertStore + Sync>(
    missing: Option<&dyn MissingEvents>,
    alerts: &S,
    tenants: &[TenantId],
    now_ms: i64,
) -> Result<Vec<FiringAlert>, AlertStoreError> {
    let Some(missing) = missing else {
        return Ok(Vec::new());
    };
    let runs = match missing
        .resent_since(now_ms.saturating_sub(RESENT_WITHIN_MS))
        .await
    {
        Ok(runs) => runs,
        Err(error) => {
            tracing::warn!(%error, "could not read the events sent again; their alert is not evaluated this pass");
            return Ok(Vec::new());
        }
    };
    let closed = alerts.list_last_resolved(AlertKind::EventsResent).await?;
    let mut stores: BTreeMap<(TenantId, &str), (i64, i64)> = BTreeMap::new();
    for run in &runs {
        let Some(&tenant) = tenants.iter().find(|id| id.to_string() == run.tenant_id) else {
            continue;
        };
        if run.ran_at_ms <= closed_until(&closed, tenant, &run.store_id) {
            continue;
        }
        let (events, last) = stores.entry((tenant, &run.store_id)).or_default();
        *events = events.saturating_add(run.events);
        *last = run.ran_at_ms.max(*last);
    }
    Ok(stores
        .into_iter()
        .map(|((tenant, store_id), (events, last))| {
            FiringAlert::new(
                AlertKind::EventsResent,
                Some(tenant),
                store_id,
                format!(
                    "the store sent {events} event(s) again that the cloud had lost; its reports count each \
                     of them once"
                ),
                json!({ "store_id": store_id, "events": events, LAST_RAN: last }),
            )
        })
        .collect())
}

/// The newest comparison that the alert a person last closed for the store covered.
fn closed_until(closed: &[AlertRecord], tenant: TenantId, store_id: &str) -> i64 {
    closed
        .iter()
        .filter(|alert| alert.tenant_id == Some(tenant) && alert.dedup_key == store_id)
        .filter_map(|alert| alert.detail.get(LAST_RAN)?.as_i64())
        .max()
        .unwrap_or(i64::MIN)
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;
    use store_postgres::{StoreGapsRow, StoreResentRow};

    use super::{GapsAcknowledged, MissingEvents, MissingFuture, closed_until, missing_alerts};
    use crate::alerts::model::{AlertKind, AlertSeverity};
    use crate::alerts::store::AlertRecord;

    #[derive(Debug)]
    struct Days(Result<Vec<StoreGapsRow>, String>);

    impl MissingEvents for Days {
        fn stores(&self) -> MissingFuture<'_, Vec<StoreGapsRow>> {
            let rows = self.0.clone();
            Box::pin(async move { rows })
        }

        fn resent_since(&self, _since_ms: i64) -> MissingFuture<'_, Vec<StoreResentRow>> {
            Box::pin(async move { Ok(Vec::new()) })
        }

        fn acknowledge(&self, _said: GapsAcknowledged) -> MissingFuture<'_, u64> {
            Box::pin(async move { Ok(0) })
        }
    }

    /// What a person closed is known by the time in the alert, for its own store and tenant only.
    #[test]
    fn a_closed_alert_covers_the_comparisons_it_named() {
        let at = |ms| pos_proto::Timestamp::from_milliseconds_since_epoch(ms).expect("an instant");
        let tenant = TenantId::new(Ulid::from_u128(1));
        let closed = [AlertRecord {
            id: "a".to_owned(),
            tenant_id: Some(tenant),
            kind: AlertKind::EventsResent,
            dedup_key: "s1".to_owned(),
            severity: AlertSeverity::Warning,
            summary: String::new(),
            detail: serde_json::json!({ "last_ran_at_ms": 40 }),
            first_seen_at: at(41),
            last_seen_at: at(90),
            resolved_at: Some(at(95)),
            acknowledged_at: Some(at(95)),
        }];
        assert_eq!(closed_until(&closed, tenant, "s1"), 40);
        assert_eq!(closed_until(&closed, tenant, "s2"), i64::MIN);
        let other = TenantId::new(Ulid::from_u128(2));
        assert_eq!(closed_until(&closed, other, "s1"), i64::MIN);
    }

    #[tokio::test]
    async fn a_store_with_a_day_short_of_events_alerts_with_the_store_and_the_days() {
        let tenant = TenantId::new(Ulid::from_u128(1));
        let short = |tenant: TenantId| StoreGapsRow {
            tenant_id: tenant.to_string(),
            store_id: "s1".to_owned(),
            days: 2,
            first_day: "2026-12-01".to_owned(),
            last_day: "2026-12-04".to_owned(),
            missing: 7,
        };
        let other = TenantId::new(Ulid::from_u128(2));
        let days = Days(Ok(vec![short(tenant), short(other)]));
        let firing = missing_alerts(Some(&days), &[tenant]).await;
        assert_eq!(firing.len(), 1, "a tenant that is not swept raises none");
        assert_eq!(firing[0].severity, AlertSeverity::Critical);
        assert_eq!(firing[0].dedup_key, "s1");
        assert_eq!(firing[0].detail["first_day"], "2026-12-01");
        assert_eq!(firing[0].detail["last_day"], "2026-12-04");
        assert_eq!(firing[0].detail["missing"], 7);
        let unread = Days(Err("down".to_owned()));
        assert!(missing_alerts(Some(&unread), &[tenant]).await.is_empty());
    }
}
