// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! [`DayStore`] over `store-postgres`.

use pos_proto::Timestamp;
use pos_proto::ids::{StoreId, TenantId};
use store_postgres::PostgresReconcile;

use super::{DayComparison, DayStore, HeldDay, ReconcileError, StoreDay};

impl DayStore for PostgresReconcile {
    async fn held_days(
        &self,
        tenant: TenantId,
        store: StoreId,
        days: &[StoreDay],
    ) -> Result<Vec<HeldDay>, ReconcileError> {
        let asked: Vec<(String, String)> = days
            .iter()
            .map(|day| (day.business_date.to_string(), day.last_event_id.to_string()))
            .collect();
        let rows = Self::held_days(self, &tenant.to_string(), &store.to_string(), &asked)
            .await
            .map_err(|error| ReconcileError::new(error.to_string()))?;
        rows.into_iter()
            .map(|row| {
                let business_date = row
                    .business_date
                    .parse()
                    .map_err(|_| ReconcileError::new("a stored business date is not a date"))?;
                // A stored event that does not read back is one the cloud does not hold.
                let last_event = row
                    .last_event
                    .and_then(|envelope| serde_json::from_str(&envelope).ok());
                Ok(HeldDay {
                    business_date,
                    events: u32::try_from(row.events).unwrap_or(u32::MAX),
                    last_event,
                })
            })
            .collect()
    }

    async fn settle_gaps(
        &self,
        tenant: TenantId,
        store: StoreId,
        found: &DayComparison,
        keep: bool,
        now: Timestamp,
    ) -> Result<(), ReconcileError> {
        let rows: Vec<store_postgres::DayGapRow> = found
            .gaps
            .iter()
            .map(|gap| store_postgres::DayGapRow {
                business_date: gap.business_date.to_string(),
                store_events: i64::from(gap.store_events),
                cloud_events: i64::from(gap.cloud_events),
            })
            .collect();
        let whole: Vec<String> = found.whole.iter().map(ToString::to_string).collect();
        self.settle_day_gaps(
            &tenant.to_string(),
            &store.to_string(),
            (&rows, &whole),
            keep,
            now.as_milliseconds_since_epoch(),
        )
        .await
        .map_err(|error| ReconcileError::new(error.to_string()))
    }
}
