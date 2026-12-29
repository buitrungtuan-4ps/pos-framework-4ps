// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert for events the cloud lost and the store can no longer send again
//! ([ADR-0381](../../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)
//! decision 6). It stands while a day is short, and clears once a comparison finds none.

use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::TenantId;
use serde_json::json;
use store_postgres::{PostgresStore, StoreGapsRow};

use super::model::{AlertKind, FiringAlert};

/// What a read of the days short of events returns.
pub type MissingFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<StoreGapsRow>, String>> + Send + 'a>>;

/// Where the days short of events are kept: a table in `store-postgres`, or a fake.
pub trait MissingEvents: Send + Sync + core::fmt::Debug {
    /// The stores with such a day.
    fn stores(&self) -> MissingFuture<'_>;
}

impl MissingEvents for PostgresStore {
    fn stores(&self) -> MissingFuture<'_> {
        Box::pin(async move {
            self.stores_with_day_gaps()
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

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;
    use store_postgres::StoreGapsRow;

    use super::{MissingEvents, MissingFuture, missing_alerts};
    use crate::alerts::model::AlertSeverity;

    #[derive(Debug)]
    struct Days(Result<Vec<StoreGapsRow>, String>);

    impl MissingEvents for Days {
        fn stores(&self) -> MissingFuture<'_> {
            let rows = self.0.clone();
            Box::pin(async move { rows })
        }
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
