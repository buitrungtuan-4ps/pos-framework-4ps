// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the log holds of a store's business days, and the days it is short of
//! ([ADR-0381](../../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)).

use pos_ports::PortError;

use crate::event_archive::DETACHED_MONTHS;
use crate::reconcile::PostgresReconcile;
use crate::store::{PostgresStore, pool_unavailable, unavailable};

/// What the log holds of one business day of a store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldDayRow {
    /// `YYYY-MM-DD`.
    pub business_date: String,
    /// How many events of the day it holds.
    pub events: i64,
    /// The envelope of the event asked about, as it was stored, if it holds it.
    pub last_event: Option<String>,
}

/// A business day the log is short of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayGapRow {
    /// `YYYY-MM-DD`.
    pub business_date: String,
    /// How many events the store counted.
    pub store_events: i64,
    /// How many the log holds.
    pub cloud_events: i64,
}

/// A store that sent events again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreResentRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// How many events.
    pub events: i64,
    /// When the comparison that sent them ran, in Unix milliseconds.
    pub ran_at_ms: i64,
}

/// A store with days the log is short of that nobody has acknowledged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreGapsRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// How many days.
    pub days: i64,
    /// The oldest of them, `YYYY-MM-DD`.
    pub first_day: String,
    /// The newest of them, `YYYY-MM-DD`.
    pub last_day: String,
    /// How many events the store counted beyond those the log holds, over those days.
    pub missing: i64,
}

impl PostgresReconcile {
    /// What the log holds of each of `days`, a date and the id of the store's last event of it. A day in a
    /// month archived for the store, or whose partition is detached to be archived, is left out: its events
    /// have left the log on purpose (ADR-0308).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn held_days(
        &self,
        tenant_id: &str,
        store_id: &str,
        days: &[(String, String)],
    ) -> Result<Vec<HeldDayRow>, PortError> {
        if days.is_empty() {
            return Ok(Vec::new());
        }
        let (dates, ids): (Vec<&str>, Vec<&str>) = days
            .iter()
            .map(|(date, id)| (date.as_str(), id.as_str()))
            .unzip();
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        // The count reads `events_tenant_store_date` alone, and the envelope is one look-up by key.
        let rows = connection
            .query(
                &format!("SELECT to_char(day.date, 'YYYY-MM-DD'), \
                        (SELECT count(*) FROM events \
                         WHERE tenant_id = $1 AND store_id = $2 AND business_date = day.date), \
                        (SELECT envelope::text FROM events \
                         WHERE business_date = day.date AND event_id = day.last_event_id \
                           AND tenant_id = $1 AND store_id = $2) \
                 FROM (SELECT to_date(asked.date, 'YYYY-MM-DD') AS date, asked.last_event_id \
                       FROM unnest($3::text[], $4::text[]) AS asked(date, last_event_id)) AS day \
                 WHERE NOT EXISTS (SELECT 1 FROM event_archive_runs AS run \
                       WHERE run.store_id = $2 AND run.month = date_trunc('month', day.date)::date) \
                   AND NOT EXISTS (SELECT 1 {DETACHED_MONTHS} \
                       AND c.relname = 'events_p_' || to_char(day.date, 'YYYY_MM')) \
                 ORDER BY day.date"),
                &[&tenant_id, &store_id, &dates, &ids],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| HeldDayRow {
                business_date: row.get(0),
                events: row.get(1),
                last_event: row.get(2),
            })
            .collect())
    }

    /// Lets go of the store's gaps of the `whole` days, and of those not among `gaps` that nobody has
    /// acknowledged. With `keep`, those in `gaps` are kept, a new one as noticed at `now_ms`; one now short
    /// of more than before is new again, whoever acknowledged it.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or a write fails.
    pub async fn settle_day_gaps(
        &self,
        tenant_id: &str,
        store_id: &str,
        (gaps, whole): (&[DayGapRow], &[String]),
        keep: bool,
        now_ms: i64,
    ) -> Result<(), PortError> {
        let dates: Vec<&str> = gaps.iter().map(|gap| gap.business_date.as_str()).collect();
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let tx = connection.transaction().await.map_err(unavailable)?;
        tx.execute(
            "DELETE FROM event_day_gaps WHERE tenant_id = $1 AND store_id = $2 \
             AND (to_char(business_date, 'YYYY-MM-DD') = ANY($4::text[]) \
                  OR (acknowledged_at_ms IS NULL \
                      AND to_char(business_date, 'YYYY-MM-DD') <> ALL($3::text[])))",
            &[&tenant_id, &store_id, &dates, &whole],
        )
        .await
        .map_err(unavailable)?;
        if keep && !gaps.is_empty() {
            let store_events: Vec<i64> = gaps.iter().map(|gap| gap.store_events).collect();
            let cloud_events: Vec<i64> = gaps.iter().map(|gap| gap.cloud_events).collect();
            tx.execute(
                "INSERT INTO event_day_gaps AS held \
                     (tenant_id, store_id, business_date, store_events, cloud_events, noticed_at_ms) \
                 SELECT $1, $2, to_date(gap.date, 'YYYY-MM-DD'), gap.store_events, gap.cloud_events, $6 \
                 FROM unnest($3::text[], $4::bigint[], $5::bigint[]) \
                      AS gap(date, store_events, cloud_events) \
                 ON CONFLICT (tenant_id, store_id, business_date) DO UPDATE \
                 SET store_events = excluded.store_events, cloud_events = excluded.cloud_events, \
                     noticed_at_ms = CASE WHEN excluded.store_events - excluded.cloud_events \
                               > held.store_events - held.cloud_events \
                          THEN excluded.noticed_at_ms ELSE held.noticed_at_ms END, \
                     acknowledged_at_ms = CASE WHEN excluded.store_events - excluded.cloud_events \
                               > held.store_events - held.cloud_events \
                          THEN NULL ELSE held.acknowledged_at_ms END, \
                     acknowledged_reason = CASE WHEN excluded.store_events - excluded.cloud_events \
                               > held.store_events - held.cloud_events \
                          THEN NULL ELSE held.acknowledged_reason END",
                &[
                    &tenant_id,
                    &store_id,
                    &dates,
                    &store_events,
                    &cloud_events,
                    &now_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)
    }
}

impl PostgresStore {
    /// Acknowledges, with `reason`, the store's gaps noticed until `noticed_until_ms` that nobody has yet, and
    /// answers how many.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn acknowledge_day_gaps(
        &self,
        tenant_id: &str,
        store_id: &str,
        noticed_until_ms: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<u64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE event_day_gaps SET acknowledged_at_ms = $5, acknowledged_reason = $4 \
                 WHERE tenant_id = $1 AND store_id = $2 AND noticed_at_ms <= $3 \
                   AND acknowledged_at_ms IS NULL",
                &[&tenant_id, &store_id, &noticed_until_ms, &reason, &now_ms],
            )
            .await
            .map_err(unavailable)
    }

    /// The comparisons since `since_ms` in which a store sent events again, oldest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn events_resent_since(
        &self,
        since_ms: i64,
    ) -> Result<Vec<StoreResentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, events_resent::bigint, ran_at FROM reconcile_runs \
                 WHERE events_resent > 0 AND ran_at >= $1 ORDER BY ran_at, run_id",
                &[&since_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoreResentRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                events: row.get(2),
                ran_at_ms: row.get(3),
            })
            .collect())
    }

    /// The stores with days the log is short of that nobody has acknowledged, by tenant and store.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stores_with_day_gaps(&self) -> Result<Vec<StoreGapsRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, count(*), \
                        to_char(min(business_date), 'YYYY-MM-DD'), \
                        to_char(max(business_date), 'YYYY-MM-DD'), \
                        sum(greatest(store_events - cloud_events, 0))::bigint \
                 FROM event_day_gaps WHERE acknowledged_at_ms IS NULL \
                 GROUP BY tenant_id, store_id ORDER BY tenant_id, store_id",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoreGapsRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                days: row.get(2),
                first_day: row.get(3),
                last_day: row.get(4),
                missing: row.get(5),
            })
            .collect())
    }
}
