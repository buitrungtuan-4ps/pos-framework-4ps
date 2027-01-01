// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Up to when each store in a report has reported
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decisions 4 and 5).

use pos_ports::PortError;
use pos_proto::ids::{StoreId, TenantId};

use crate::rollup_rows::PostgresRollups;
use crate::store::{pool_unavailable, unavailable};

/// What the cloud knows of one store's reporting. Times are Unix milliseconds by the cloud's clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreReportedRow {
    /// The store.
    pub store_id: String,
    /// Its name.
    pub name: String,
    /// When it last made contact, or `None` if it never has.
    pub last_seen_at_ms: Option<i64>,
    /// Up to when it has sent everything it had committed, or `None` if it has not said.
    pub sent_until_ms: Option<i64>,
    /// Whether the reports have counted what it had sent by then.
    pub counted: bool,
    /// The days in the window the cloud is short of events for, `YYYY-MM-DD`.
    pub days_missing_events: Vec<String>,
    /// The days in the window whose figures are not what the log gives.
    pub days_that_differ: Vec<String>,
}

impl PostgresRollups {
    /// How far one store has reported, or each of the tenant's active ones, by name. The days are those
    /// between `from` and `to` (inclusive, either open).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stores_reported(
        &self,
        tenant: TenantId,
        store_id: Option<StoreId>,
        (from, to): (Option<&str>, Option<&str>),
    ) -> Result<Vec<StoreReportedRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        // The two tables of days hold a row only for a day that is wrong, so they are small.
        let rows = connection
            .query(
                "WITH short AS ( \
                     SELECT store_id, array_agg(business_date::text ORDER BY business_date) AS days \
                     FROM event_day_gaps WHERE tenant_id = $1 \
                       AND ($3::text IS NULL OR business_date >= $3::text::date) \
                       AND ($4::text IS NULL OR business_date <= $4::text::date) GROUP BY store_id \
                 ), wrong AS ( \
                     SELECT store_id, array_agg(business_date::text ORDER BY business_date) AS days \
                     FROM rollup_differences WHERE tenant_id = $1 AND checkable \
                       AND ($3::text IS NULL OR business_date >= $3::text::date) \
                       AND ($4::text IS NULL OR business_date <= $4::text::date) GROUP BY store_id \
                 ) \
                 SELECT s.store_id, s.name, l.last_seen_at, l.all_sent_until, \
                     COALESCE(r.cursor_position, 0) >= COALESCE(l.all_sent_position, 0), \
                     COALESCE(short.days, '{}'), COALESCE(wrong.days, '{}') \
                 FROM stores s \
                 LEFT JOIN store_liveness l ON l.tenant_id = s.tenant_id AND l.store_id = s.store_id \
                 LEFT JOIN rollup_heads r ON r.tenant_id = s.tenant_id AND r.store_id = s.store_id \
                 LEFT JOIN short ON short.store_id = s.store_id \
                 LEFT JOIN wrong ON wrong.store_id = s.store_id \
                 WHERE s.tenant_id = $1 \
                   AND CASE WHEN $2::text IS NULL THEN s.status = 'active' ELSE s.store_id = $2 END \
                 ORDER BY s.name, s.store_id",
                &[
                    &tenant.to_string(),
                    &store_id.map(|id| id.to_string()),
                    &from,
                    &to,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoreReportedRow {
                store_id: row.get(0),
                name: row.get(1),
                last_seen_at_ms: row.get(2),
                sent_until_ms: row.get(3),
                counted: row.get(4),
                days_missing_events: row.get(5),
                days_that_differ: row.get(6),
            })
            .collect())
    }
}
