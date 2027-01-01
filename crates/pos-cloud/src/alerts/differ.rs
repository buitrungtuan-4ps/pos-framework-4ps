// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert for a closed day whose figures are not what the log gives
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 8). It stands while such a day has not been found equal and nobody has acknowledged it. A day
//! that cannot be checked raises none.

use core::future::Future;
use core::pin::Pin;

use pos_cloud_reports::dashboard::check::Figure;
use pos_proto::ids::TenantId;
use serde_json::json;
use store_postgres::{PostgresRollups, StoreDifferencesRow};

use super::missing::GapsAcknowledged;
use super::model::{AlertKind, FiringAlert};

/// What a call of [`DifferingReports`] returns.
pub type DifferFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// What the checks found: tables in `store-postgres`, or a fake.
pub trait DifferingReports: Send + Sync + core::fmt::Debug {
    /// The stores with a day that differs and that nobody has acknowledged.
    fn stores(&self) -> DifferFuture<'_, Vec<StoreDifferencesRow>>;
    /// Acknowledges a store's days, which are kept and raise the alert no more; answers how many.
    fn acknowledge(&self, said: GapsAcknowledged) -> DifferFuture<'_, u64>;
}

impl DifferingReports for PostgresRollups {
    fn stores(&self) -> DifferFuture<'_, Vec<StoreDifferencesRow>> {
        Box::pin(async move {
            self.stores_with_differences()
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn acknowledge(&self, said: GapsAcknowledged) -> DifferFuture<'_, u64> {
        Box::pin(async move {
            let tenant = said.tenant.to_string();
            let key = (tenant.as_str(), said.store_id.as_str());
            self.acknowledge_differences(key, said.noticed_until_ms, &said.reason, said.now_ms)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

/// The alerts for `tenants`, one a store. A failed read is logged and raises none.
///
/// The summary names the figures and no amount: it leaves the console by webhook and email, and amounts are
/// for those who may read revenue.
pub async fn differ_alerts(
    reports: Option<&dyn DifferingReports>,
    tenants: &[TenantId],
) -> Vec<FiringAlert> {
    let Some(reports) = reports else {
        return Vec::new();
    };
    let rows = match reports.stores().await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "could not read the days that differ; their alert is not evaluated this pass");
            return Vec::new();
        }
    };
    rows.iter()
        .filter_map(|row| {
            let tenant = tenants
                .iter()
                .copied()
                .find(|tenant| tenant.to_string() == row.tenant_id)?;
            let figures: Vec<Figure> = serde_json::from_str(&row.figures).unwrap_or_default();
            let names: Vec<String> = figures.into_iter().map(|figure| figure.figure).collect();
            Some(FiringAlert::new(
                AlertKind::ReportsDiffer,
                Some(tenant),
                row.store_id.as_str(),
                format!(
                    "the reports of {} business day(s) of the store are not what its events give; on {}: {}",
                    row.days,
                    row.newest_day,
                    names.join(", ")
                ),
                json!({
                    "store_id": row.store_id,
                    "days": row.days,
                    "business_date": row.newest_day,
                    "figures": names,
                }),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::TenantId;
    use pos_proto::ulid::Ulid;
    use store_postgres::StoreDifferencesRow;

    use super::{DifferFuture, DifferingReports, differ_alerts};
    use crate::alerts::missing::GapsAcknowledged;
    use crate::alerts::model::AlertSeverity;

    #[derive(Debug)]
    struct One(StoreDifferencesRow);

    impl DifferingReports for One {
        fn stores(&self) -> DifferFuture<'_, Vec<StoreDifferencesRow>> {
            Box::pin(async move { Ok(vec![self.0.clone()]) })
        }

        fn acknowledge(&self, _said: GapsAcknowledged) -> DifferFuture<'_, u64> {
            Box::pin(async move { Ok(0) })
        }
    }

    #[tokio::test]
    async fn the_alert_names_the_store_the_day_and_the_figures_and_no_amount() {
        let tenant = TenantId::new(Ulid::from_u128(1));
        let found = One(StoreDifferencesRow {
            tenant_id: tenant.to_string(),
            store_id: "s1".to_owned(),
            days: 2,
            newest_day: "2026-12-04".to_owned(),
            figures: r#"[{"figure":"revenue.net","reported":987654,"from_log":1}]"#.to_owned(),
        });
        let firing = differ_alerts(Some(&found), &[tenant]).await;
        assert_eq!(firing.len(), 1);
        assert_eq!(firing[0].severity, AlertSeverity::Critical);
        assert_eq!(firing[0].dedup_key, "s1");
        assert_eq!(firing[0].detail["business_date"], "2026-12-04");
        assert_eq!(firing[0].detail["figures"][0], "revenue.net");
        let sent = format!("{} {}", firing[0].summary, firing[0].detail);
        assert!(
            sent.contains("revenue.net") && !sent.contains("987654"),
            "{sent}"
        );
        let other = TenantId::new(Ulid::from_u128(2));
        assert!(differ_alerts(Some(&found), &[other]).await.is_empty());
    }
}
