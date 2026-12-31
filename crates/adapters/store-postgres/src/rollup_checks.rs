// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The closed days whose figures are held against the log
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 7): which days are due, a day as counted, its events once more, and what differed.

use core::fmt::Write as _;

use pos_ports::event_store::LogPosition;
use pos_ports::{PortError, PortName, TxContext as _};
use pos_proto::ids::{StoreId, TenantId};

use crate::event_archive::DETACHED_MONTHS;
use crate::log_position;
use crate::rollup_rows::{DAY_COLUMNS, PostgresRollups, RollupDayText, day_of};
use crate::store::{pool_unavailable, unavailable};
use crate::tx::PgTx;

/// How many events one read of a replay returns.
const REPLAY_PAGE: u32 = 1_000;

/// One day that is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayToCheck {
    /// Its tenant.
    pub tenant: TenantId,
    /// Its store.
    pub store: StoreId,
    /// `YYYY-MM-DD`.
    pub business_date: String,
}

/// A day's figures as counted, and how far the count had come: read in one statement, so they agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountedDay {
    /// The day's figures.
    pub day: RollupDayText,
    /// The last event counted when they were read.
    pub counted_until: LogPosition,
    /// The position the day was last written at.
    pub written_position: i64,
}

/// The order a replay reads events in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayOrder {
    /// As they were stored, which is how the reports counted them.
    Arrival,
    /// By their ids, which is how a store's box made them.
    Id,
}


/// What a check found of a day that is not equal to the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DifferenceRow {
    /// Whether the log reaches back far enough to say so; if not, the day cannot be checked.
    pub checkable: bool,
    /// The figures that differ, as JSON text.
    pub figures: String,
    /// When, in Unix milliseconds.
    pub found_at_ms: i64,
}

/// A store with days that differ and that nobody has acknowledged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreDifferencesRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// How many days.
    pub days: i64,
    /// The newest of them, `YYYY-MM-DD`.
    pub newest_day: String,
    /// The newest one's figures, as JSON text.
    pub figures: String,
}

/// A store's events read once more, a page at a time, from a cursor of the database's.
#[derive(Debug)]
pub struct LogReplay {
    tx: PgTx,
}

impl LogReplay {
    /// The next events as JSON text, or none after the last.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn next(&mut self) -> Result<Vec<String>, PortError> {
        let rows = self
            .tx
            .client()?
            .query(&format!("FETCH {REPLAY_PAGE} FROM replay"), &[])
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    /// Gives the connection back.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn finish(self) -> Result<(), PortError> {
        self.tx.rollback().await
    }
}

impl PostgresRollups {
    /// The closed days written since their last check, or only those a person asked for, oldest first within
    /// a store. A day is closed once the store has traded on a later one, or from two days before `today`
    /// (`YYYY-MM-DD`, UTC), when it has ended in every time zone. A day in a month out of the log is left
    /// for when the month is back.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn days_to_check(
        &self,
        today: &str,
        asked_only: bool,
        limit: i64,
    ) -> Result<Vec<DayToCheck>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT d.tenant_id, d.store_id, d.business_date::text FROM rollup_days d \
                     WHERE d.to_check AND (d.check_asked OR NOT $2) \
                       AND (d.business_date < $1::text::date - 1 OR d.business_date < ( \
                           SELECT max(n.business_date) FROM rollup_days n \
                           WHERE n.tenant_id = d.tenant_id AND n.store_id = d.store_id)) \
                       AND NOT EXISTS (SELECT 1 FROM event_archive_runs r \
                           WHERE r.store_id = d.store_id \
                             AND r.month = date_trunc('month', d.business_date)::date \
                             AND NOT EXISTS (SELECT 1 FROM event_archive_holds h \
                                 WHERE h.month = r.month AND h.restored_time_ms IS NOT NULL \
                                   AND h.hold_until > $1::text::date)) \
                       AND NOT EXISTS (SELECT 1 {DETACHED_MONTHS} \
                           AND c.relname = 'events_p_' || to_char(d.business_date, 'YYYY_MM')) \
                     ORDER BY d.tenant_id, d.store_id, d.business_date LIMIT $3"
                ),
                &[&today, &asked_only, &limit],
            )
            .await
            .map_err(unavailable)?;
        rows.iter()
            .map(|row| {
                let broken = |_| {
                    PortError::internal(PortName::EventStore, "a report's row has no such store")
                };
                Ok(DayToCheck {
                    tenant: row.get::<_, &str>(0).parse().map_err(broken)?,
                    store: row.get::<_, &str>(1).parse().map_err(broken)?,
                    business_date: row.get(2),
                })
            })
            .collect()
    }

    /// The day as counted, or `None` where it has no row any more: the store was reset.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn counted_day(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        business_date: &str,
    ) -> Result<Option<CountedDay>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {DAY_COLUMNS}, cursor_position, cursor_event_id, written_position \
                     FROM rollup_days JOIN rollup_heads USING (tenant_id, store_id) \
                     WHERE tenant_id = $1 AND store_id = $2 AND business_date = $3::text::date"
                ),
                &[&tenant.to_string(), &store_id.to_string(), &business_date],
            )
            .await
            .map_err(unavailable)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(
            log_position::read(row.get(5), row.get(6))?.map(|counted_until| CountedDay {
                day: day_of(&row),
                counted_until,
                written_position: row.get(7),
            }),
        )
    }

    /// Opens the store's events up to `until`, of the days within `around` days of a date or of every day.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn replay(
        &self,
        (tenant, store_id): (TenantId, StoreId),
        around: Option<(&str, u32)>,
        until: LogPosition,
        order: ReplayOrder,
    ) -> Result<LogReplay, PortError> {
        let tx = PgTx::new(self.pool.get().await.map_err(pool_unavailable)?);
        let client = tx.client()?;
        client
            .batch_execute("BEGIN READ ONLY")
            .await
            .map_err(unavailable)?;
        // A `DECLARE` takes no parameters. The ids and the position are the types' own text, and the date is
        // one PostgreSQL wrote; it is checked all the same.
        let (position, event_id) = log_position::columns(until);
        let mut sql = format!(
            "DECLARE replay NO SCROLL CURSOR FOR SELECT envelope::text FROM events \
             WHERE tenant_id = '{tenant}' AND store_id = '{store_id}' \
               AND (position, event_id) <= ({position}, '{event_id}')"
        );
        if let Some((date, days)) = around {
            let date: pos_proto::BusinessDate = date.parse().map_err(|_| {
                PortError::invalid_argument(PortName::EventStore, "the day is not a date")
            })?;
            let _ = write!(
                sql,
                " AND business_date BETWEEN '{date}'::date - {days} AND '{date}'::date + {days}"
            );
        }
        sql.push_str(match order {
            ReplayOrder::Arrival => " ORDER BY position, event_id",
            ReplayOrder::Id => " ORDER BY event_id",
        });
        client.batch_execute(&sql).await.map_err(unavailable)?;
        Ok(LogReplay { tx })
    }

    /// Whether the log still holds the store's first event: no month of it was archived, and none is on its
    /// way out.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn log_is_whole(&self, store_id: StoreId) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                &format!(
                    "SELECT NOT EXISTS (SELECT 1 FROM event_archive_runs WHERE store_id = $1) \
                     AND NOT EXISTS (SELECT 1 {DETACHED_MONTHS})"
                ),
                &[&store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Keeps what a check found, `None` for a day equal to the log, unless the day was written since
    /// `written_position`: it is then due again. An acknowledged difference stays so while its figures do.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached; nothing is then kept.
    pub async fn record_check(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        (business_date, written_position): (&str, i64),
        found: Option<&DifferenceRow>,
    ) -> Result<(), PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let (tenant, store) = (tenant.to_string(), store_id.to_string());
        let current = transaction
            .execute(
                "UPDATE rollup_days SET to_check = false, check_asked = false \
                 WHERE tenant_id = $1 AND store_id = $2 AND business_date = $3::text::date \
                   AND written_position = $4",
                &[&tenant, &store, &business_date, &written_position],
            )
            .await
            .map_err(unavailable)?;
        if current == 0 {
            return Ok(());
        }
        match found {
            None => {
                transaction
                    .execute(
                        "DELETE FROM rollup_differences WHERE tenant_id = $1 AND store_id = $2 \
                         AND business_date = $3::text::date",
                        &[&tenant, &store, &business_date],
                    )
                    .await
            }
            Some(found) => {
                transaction
                    .execute(
                        "INSERT INTO rollup_differences AS held (tenant_id, store_id, business_date, \
                             checkable, figures, found_at_ms) \
                         VALUES ($1, $2, $3::text::date, $4, $5::text::jsonb, $6) \
                         ON CONFLICT (tenant_id, store_id, business_date) DO UPDATE SET \
                             checkable = excluded.checkable, figures = excluded.figures, \
                             found_at_ms = excluded.found_at_ms, \
                             acknowledged_at_ms = CASE WHEN held.figures = excluded.figures \
                                 THEN held.acknowledged_at_ms END, \
                             acknowledged_reason = CASE WHEN held.figures = excluded.figures \
                                 THEN held.acknowledged_reason END",
                        &[
                            &tenant,
                            &store,
                            &business_date,
                            &found.checkable,
                            &found.figures,
                            &found.found_at_ms,
                        ],
                    )
                    .await
            }
        }
        .map_err(unavailable)?;
        transaction.commit().await.map_err(unavailable)
    }

    /// Makes the store's days between `from` and `to` (inclusive, either open) due at once, and says how many.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn ask_check(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        (from, to): (Option<&str>, Option<&str>),
    ) -> Result<u64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE rollup_days SET to_check = true, check_asked = true \
                 WHERE tenant_id = $1 AND store_id = $2 \
                   AND ($3::text IS NULL OR business_date >= $3::text::date) \
                   AND ($4::text IS NULL OR business_date <= $4::text::date)",
                &[&tenant.to_string(), &store_id.to_string(), &from, &to],
            )
            .await
            .map_err(unavailable)
    }

    /// The stores with a day that is not what the log gives and that nobody has acknowledged.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stores_with_differences(&self) -> Result<Vec<StoreDifferencesRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT DISTINCT ON (tenant_id, store_id) tenant_id, store_id, \
                     count(*) OVER (PARTITION BY tenant_id, store_id), business_date::text, \
                     figures::text \
                 FROM rollup_differences WHERE checkable AND acknowledged_at_ms IS NULL \
                 ORDER BY tenant_id, store_id, business_date DESC",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoreDifferencesRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                days: row.get(2),
                newest_day: row.get(3),
                figures: row.get(4),
            })
            .collect())
    }

    /// Acknowledges, with `reason`, the store's differences found until `found_until_ms` that nobody has yet,
    /// and answers how many.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn acknowledge_differences(
        &self,
        (tenant_id, store_id): (&str, &str),
        found_until_ms: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<u64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE rollup_differences SET acknowledged_at_ms = $5, acknowledged_reason = $4 \
                 WHERE tenant_id = $1 AND store_id = $2 AND found_at_ms <= $3 AND checkable \
                   AND acknowledged_at_ms IS NULL",
                &[&tenant_id, &store_id, &found_until_ms, &reason, &now_ms],
            )
            .await
            .map_err(unavailable)
    }
}
