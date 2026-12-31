// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rows behind event retention
//! ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)):
//! the policies, the monthly partitions kept ahead of need, a month's events read out for the
//! archive, the archive ledger, and restore holds.
//!
//! This module moves rows and nothing else. What a policy means, when a month may leave and what
//! the object store holds are `pos-cloud`'s to decide. Run by the trusted pool-owner connection,
//! across tenants, like `store_liveness`.

use pos_ports::PortError;
use pos_ports::PortName;

use crate::store::{PostgresStore, pool_unavailable, unavailable};

/// A business month, as the first day of it.
///
/// Parsed rather than trusted, because a month names a table (`events_p_YYYY_MM`) and a table name
/// cannot be a bound parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArchiveMonth {
    year: u16,
    month: u8,
}

impl ArchiveMonth {
    /// The month `year`-`month`.
    ///
    /// # Errors
    ///
    /// [`PortError::invalid_argument`] unless `year` is 1000–9999 and `month` 1–12.
    pub fn new(year: u16, month: u8) -> Result<Self, PortError> {
        if (1000..=9999).contains(&year) && (1..=12).contains(&month) {
            Ok(Self { year, month })
        } else {
            Err(PortError::invalid_argument(
                PortName::EventStore,
                "a month is a year from 1000 to 9999 and a month from 1 to 12",
            ))
        }
    }

    /// The year.
    #[must_use]
    pub const fn year(self) -> u16 {
        self.year
    }

    /// The month, 1 through 12.
    #[must_use]
    pub const fn month(self) -> u8 {
        self.month
    }

    /// The first day, `YYYY-MM-01`.
    #[must_use]
    pub fn first_day(self) -> String {
        format!("{:04}-{:02}-01", self.year, self.month)
    }

    /// The month's partition, `events_p_YYYY_MM`, as `create_events_partition` names it.
    #[must_use]
    pub fn partition(self) -> String {
        format!("events_p_{:04}_{:02}", self.year, self.month)
    }
}

/// The months' tables that stand outside the log, as `c`: a run detached them and has not dropped them.
pub(crate) const DETACHED_MONTHS: &str = "FROM pg_class c \
     WHERE c.relkind = 'r' AND c.relname ~ '^events_p_[0-9]{4}_[0-9]{2}$' \
       AND NOT EXISTS (SELECT 1 FROM pg_inherits i WHERE i.inhrelid = c.oid)";

/// One scope's policy row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetentionPolicyRow {
    /// The tenant the row is for, or `None` for every tenant.
    pub tenant_id: Option<String>,
    /// The country the row is for (ISO 3166-1 alpha-2), or `None` for every country.
    pub country_code: Option<String>,
    /// Months a business month stays in PostgreSQL after it ends, or `None` for no say.
    pub hot_months: Option<i32>,
    /// Months a month's archive is kept after it ends, or `None` for no say.
    pub archive_keep_months: Option<i32>,
    /// When the row was last written, Unix ms.
    pub updated_time_ms: i64,
    /// Who last wrote it.
    pub updated_by: String,
}

/// What [`PostgresStore::ensure_month_partition`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionEnsured {
    /// The partition was created.
    Created,
    /// It was already there, attached or detached.
    Present,
    /// `events_default` already holds rows of the month, which PostgreSQL would refuse to move. The
    /// month stays in the default partition and is archived from it by range.
    DefaultHoldsRows,
}

/// Where a month's partition stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionState {
    /// Attached to `events`.
    Attached,
    /// A table of that name exists but is not attached: a run detached it and has not dropped it.
    Detached,
    /// No such table.
    Absent,
}

/// Which table a month is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonthTable {
    /// The month's own partition, attached or detached.
    Partition(ArchiveMonth),
    /// The month's rows in `events_default`.
    Default(ArchiveMonth),
}

impl MonthTable {
    fn month(self) -> ArchiveMonth {
        match self {
            Self::Partition(month) | Self::Default(month) => month,
        }
    }

    fn table(self) -> String {
        match self {
            Self::Partition(month) => month.partition(),
            Self::Default(_) => "events_default".to_owned(),
        }
    }
}

/// One stored event, exactly as the log holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEvent {
    /// `YYYY-MM-DD`.
    pub business_date: String,
    /// The event's ULID.
    pub event_id: String,
    /// The envelope's stored bytes.
    pub envelope: String,
}

/// One verified archive of a store-month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveRunRow {
    /// The run's identifier, unique.
    pub run_id: String,
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// The month archived.
    pub month: ArchiveMonth,
    /// Events written.
    pub events: i64,
    /// Parts written.
    pub parts: i32,
    /// The manifest's key in the object store.
    pub manifest_key: String,
    /// The highest receipt number among the run's settled bills, if any.
    pub max_receipt_number: Option<i64>,
    /// When the run was recorded, Unix ms.
    pub archived_time_ms: i64,
}

impl PostgresStore {
    /// Every policy row.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn retention_policies(&self) -> Result<Vec<RetentionPolicyRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, country_code, hot_months, archive_keep_months, \
                        updated_time_ms, updated_by \
                 FROM event_retention_policies ORDER BY tenant_id NULLS FIRST, country_code NULLS FIRST",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| RetentionPolicyRow {
                tenant_id: row.get(0),
                country_code: row.get(1),
                hot_months: row.get(2),
                archive_keep_months: row.get(3),
                updated_time_ms: row.get(4),
                updated_by: row.get(5),
            })
            .collect())
    }

    /// Writes a scope's policy, replacing the one it had.
    ///
    /// # Errors
    ///
    /// [`PortError::invalid_argument`] if a value is outside the migration's bounds or the country is
    /// not two capital letters, or [`PortError::unavailable`] if the database cannot be reached.
    pub async fn put_retention_policy(&self, row: &RetentionPolicyRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO event_retention_policies \
                     (tenant_id, country_code, hot_months, archive_keep_months, updated_time_ms, updated_by) \
                 VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT ((coalesce(tenant_id, '')), (coalesce(country_code, ''))) DO UPDATE SET \
                     hot_months = EXCLUDED.hot_months, \
                     archive_keep_months = EXCLUDED.archive_keep_months, \
                     updated_time_ms = EXCLUDED.updated_time_ms, \
                     updated_by = EXCLUDED.updated_by",
                &[
                    &row.tenant_id,
                    &row.country_code,
                    &row.hot_months,
                    &row.archive_keep_months,
                    &row.updated_time_ms,
                    &row.updated_by,
                ],
            )
            .await
            .map_err(|error| {
                if error.code() == Some(&tokio_postgres::error::SqlState::CHECK_VIOLATION) {
                    PortError::invalid_argument(
                        PortName::EventStore,
                        "a retention value or country is outside its bounds",
                    )
                } else {
                    unavailable(error)
                }
            })?;
        Ok(())
    }

    /// Every store in the registry, whatever its status, as `(tenant_id, store_id)`. An archived
    /// store's events answer to its policy as much as an active store's.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn registered_stores(&self) -> Result<Vec<(String, String)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id FROM stores ORDER BY tenant_id, store_id",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }

    /// The earliest business date in the log, or `None` when it is empty. Each partition answers
    /// from its primary key, so this is cheap at any size.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn oldest_business_date(&self) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "SELECT to_char(min(business_date), 'YYYY-MM-DD') FROM events",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Where `month`'s partition stands.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn month_partition_state(
        &self,
        month: ArchiveMonth,
    ) -> Result<PartitionState, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM pg_class WHERE relname = $1 AND relkind = 'r'), \
                        EXISTS (SELECT 1 FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid \
                                WHERE c.relname = $1 AND i.inhparent = 'events'::regclass)",
                &[&month.partition()],
            )
            .await
            .map_err(unavailable)?;
        Ok(match (row.get::<_, bool>(0), row.get::<_, bool>(1)) {
            (_, true) => PartitionState::Attached,
            (true, false) => PartitionState::Detached,
            (false, false) => PartitionState::Absent,
        })
    }

    /// Whether `events_default` holds any row of `month`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn default_holds_month(&self, month: ArchiveMonth) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM events_default \
                    WHERE business_date >= to_date($1, 'YYYY-MM-DD') \
                      AND business_date < to_date($1, 'YYYY-MM-DD') + interval '1 month')",
                &[&month.first_day()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Creates `month`'s partition unless it is there or the default partition already holds rows
    /// of it (ADR-0022, ADR-0308 decision 3).
    ///
    /// A row arriving between the check and the create makes PostgreSQL refuse the create; that
    /// answers [`PortError::unavailable`], and the next run finds the row and skips the month.
    ///
    /// The create locks the whole log, and every append queues behind one that waits for a long read to end.
    /// So it waits at most `lock_timeout_ms`: partitions are made months ahead, and the next run tries again.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or refuses the create, or the lock was not
    /// had in time.
    pub async fn ensure_month_partition(
        &self,
        month: ArchiveMonth,
        lock_timeout_ms: u32,
    ) -> Result<PartitionEnsured, PortError> {
        if self.month_partition_state(month).await? != PartitionState::Absent {
            return Ok(PartitionEnsured::Present);
        }
        if self.default_holds_month(month).await? {
            return Ok(PartitionEnsured::DefaultHoldsRows);
        }
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let tx = connection.transaction().await.map_err(unavailable)?;
        tx.batch_execute(&format!("SET LOCAL lock_timeout = {lock_timeout_ms}"))
            .await
            .map_err(unavailable)?;
        tx.execute(
            "SELECT create_events_partition(to_date($1, 'YYYY-MM-DD'))",
            &[&month.first_day()],
        )
        .await
        .map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(PartitionEnsured::Created)
    }

    /// Detaches `month`'s partition from `events`, waiting at most `lock_timeout_ms` for the lock so
    /// ingest is never held behind it. Late events for the month then land in `events_default`.
    ///
    /// `false`, with the month still attached, while the rollup has an event of it to count: it reads the
    /// log, and a detached month is out of it (ADR-0384 decision 7). Asked with the lock held, so no event
    /// arrives between the answer and the detach. Only a store whose log is past its cursor is looked at.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the lock was not had in
    /// time; the next run tries again.
    pub async fn detach_month_partition(
        &self,
        month: ArchiveMonth,
        lock_timeout_ms: u32,
    ) -> Result<bool, PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let tx = connection.transaction().await.map_err(unavailable)?;
        let partition = month.partition();
        tx.batch_execute(&format!(
            "SET LOCAL lock_timeout = {lock_timeout_ms}; ALTER TABLE events DETACH PARTITION {partition}"
        ))
        .await
        .map_err(unavailable)?;
        let to_count: bool = tx
            .query_one(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM store_log_heads h LEFT JOIN rollup_heads r \
                         ON r.tenant_id = h.tenant_id AND r.store_id = h.store_id \
                     WHERE h.last_position > COALESCE(r.cursor_position, 0) \
                       AND EXISTS (SELECT 1 FROM {partition} e WHERE e.store_id = h.store_id \
                           AND e.position > COALESCE(r.cursor_position, 0)))"
                ),
                &[],
            )
            .await
            .map_err(unavailable)?
            .get(0);
        if to_count {
            tx.rollback().await.map_err(unavailable)?;
            return Ok(false);
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(true)
    }

    /// Every month whose partition a run detached and has not dropped, oldest first. A crash
    /// between the detach and the drop leaves one, and the next run picks it up.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn detached_months(&self) -> Result<Vec<ArchiveMonth>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT substr(c.relname, 10, 4)::int, substr(c.relname, 15, 2)::int \
                     {DETACHED_MONTHS} ORDER BY c.relname"
                ),
                &[],
            )
            .await
            .map_err(unavailable)?;
        rows.iter()
            .map(|row| {
                let year: i32 = row.get(0);
                let month: i32 = row.get(1);
                ArchiveMonth::new(
                    u16::try_from(year).unwrap_or(0),
                    u8::try_from(month).unwrap_or(0),
                )
            })
            .collect()
    }

    /// How many rows of the month `table` holds, across every store. The job compares it with what
    /// it exported before dropping a partition, so a row of a store the registry does not list is
    /// never dropped unarchived.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn month_row_count(&self, table: MonthTable) -> Result<i64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let sql = format!(
            "SELECT count(*) FROM {} WHERE business_date >= to_date($1, 'YYYY-MM-DD') \
               AND business_date < to_date($1, 'YYYY-MM-DD') + interval '1 month'",
            table.table()
        );
        let row = connection
            .query_one(&sql, &[&table.month().first_day()])
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Drops `month`'s partition once it is detached. Refuses an attached one, so a mistaken call
    /// can never take a live month out of the log.
    ///
    /// # Errors
    ///
    /// [`PortError::failed_precondition`] if the partition is still attached, or
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn drop_detached_partition(&self, month: ArchiveMonth) -> Result<(), PortError> {
        match self.month_partition_state(month).await? {
            PartitionState::Absent => Ok(()),
            PartitionState::Attached => Err(PortError::failed_precondition(
                PortName::EventStore,
                "a partition still attached to the log is never dropped",
            )),
            PartitionState::Detached => {
                let connection = self.pool.get().await.map_err(pool_unavailable)?;
                connection
                    .batch_execute(&format!("DROP TABLE {}", month.partition()))
                    .await
                    .map_err(unavailable)
            }
        }
    }

    /// A page of one store's events of a month from `table`, in `event_id` order, after `after`. From the
    /// default partition, only events the rollup has counted: the others stay in the log until it has
    /// (ADR-0384 decision 7).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn month_events_page(
        &self,
        table: MonthTable,
        store_id: &str,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Vec<StoredEvent>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let counted = match table {
            MonthTable::Partition(_) => "",
            MonthTable::Default(_) => {
                "AND position <= COALESCE((SELECT max(cursor_position) FROM rollup_heads \
                     WHERE store_id = $1), 0)"
            }
        };
        let sql = format!(
            "SELECT to_char(business_date, 'YYYY-MM-DD'), event_id, envelope::text FROM {} \
             WHERE store_id = $1 AND business_date >= to_date($2, 'YYYY-MM-DD') \
               AND business_date < to_date($2, 'YYYY-MM-DD') + interval '1 month' \
               AND event_id > $3 {counted} ORDER BY event_id LIMIT $4",
            table.table()
        );
        let rows = connection
            .query(
                &sql,
                &[
                    &store_id,
                    &table.month().first_day(),
                    &after.unwrap_or(""),
                    &limit,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| StoredEvent {
                business_date: row.get(0),
                event_id: row.get(1),
                envelope: row.get(2),
            })
            .collect())
    }

    /// Deletes exactly `keys` (`(business_date, event_id)`) of `month` from `events_default`,
    /// answering how many went. Exact keys rather than a range, so a late event that arrived after
    /// the export is never deleted unarchived.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete_archived_from_default(
        &self,
        month: ArchiveMonth,
        keys: &[(String, String)],
    ) -> Result<u64, PortError> {
        if keys.is_empty() {
            return Ok(0);
        }
        let (dates, ids): (Vec<&str>, Vec<&str>) = keys
            .iter()
            .map(|(date, id)| (date.as_str(), id.as_str()))
            .unzip();
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "DELETE FROM events_default d USING \
                     unnest($1::text[], $2::text[]) AS k(business_date, event_id) \
                 WHERE d.business_date = to_date(k.business_date, 'YYYY-MM-DD') \
                   AND d.event_id = k.event_id \
                   AND d.business_date >= to_date($3, 'YYYY-MM-DD') \
                   AND d.business_date < to_date($3, 'YYYY-MM-DD') + interval '1 month'",
                &[&dates, &ids, &month.first_day()],
            )
            .await
            .map_err(unavailable)
    }

    /// Records a verified archive run.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn record_archive_run(&self, run: &ArchiveRunRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO event_archive_runs (run_id, tenant_id, store_id, month, events, parts, \
                     manifest_key, max_receipt_number, archived_time_ms) \
                 VALUES ($1, $2, $3, to_date($4, 'YYYY-MM-DD'), $5, $6, $7, $8, $9) \
                 ON CONFLICT (run_id) DO NOTHING",
                &[
                    &run.run_id,
                    &run.tenant_id,
                    &run.store_id,
                    &run.month.first_day(),
                    &run.events,
                    &run.parts,
                    &run.manifest_key,
                    &run.max_receipt_number,
                    &run.archived_time_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Every archive run whose objects have not been deleted, oldest month first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn live_archive_runs(&self) -> Result<Vec<ArchiveRunRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT run_id, tenant_id, store_id, extract(year FROM month)::int, \
                        extract(month FROM month)::int, events, parts, manifest_key, \
                        max_receipt_number, archived_time_ms \
                 FROM event_archive_runs WHERE deleted_time_ms IS NULL \
                 ORDER BY month, tenant_id, store_id, run_id",
                &[],
            )
            .await
            .map_err(unavailable)?;
        rows.iter()
            .map(|row| {
                let year: i32 = row.get(3);
                let month: i32 = row.get(4);
                Ok(ArchiveRunRow {
                    run_id: row.get(0),
                    tenant_id: row.get(1),
                    store_id: row.get(2),
                    month: ArchiveMonth::new(
                        u16::try_from(year).unwrap_or(0),
                        u8::try_from(month).unwrap_or(0),
                    )?,
                    events: row.get(5),
                    parts: row.get(6),
                    manifest_key: row.get(7),
                    max_receipt_number: row.get(8),
                    archived_time_ms: row.get(9),
                })
            })
            .collect()
    }

    /// Stamps a run's objects as deleted.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn mark_archive_run_deleted(
        &self,
        run_id: &str,
        deleted_time_ms: i64,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE event_archive_runs SET deleted_time_ms = $2 \
                 WHERE run_id = $1 AND deleted_time_ms IS NULL",
                &[&run_id, &deleted_time_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Keeps `month` hot until `hold_until` (`YYYY-MM-DD`), for a restore about to begin. The hold is not
    /// yet stamped as restored ([`Self::stamp_restored`]).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn hold_month(&self, month: ArchiveMonth, hold_until: &str) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO event_archive_holds (month, hold_until) \
                 VALUES (to_date($1, 'YYYY-MM-DD'), to_date($2, 'YYYY-MM-DD')) \
                 ON CONFLICT (month) DO UPDATE SET hold_until = EXCLUDED.hold_until, \
                     restored_time_ms = NULL",
                &[&month.first_day(), &hold_until],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Stamps `month`'s hold: every event of its archive is back in the log (ADR-0357 decision 3).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stamp_restored(
        &self,
        month: ArchiveMonth,
        restored_time_ms: i64,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE event_archive_holds SET restored_time_ms = $2 \
                 WHERE month = to_date($1, 'YYYY-MM-DD')",
                &[&month.first_day(), &restored_time_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// The date `month` is held hot until, if a restore holds it.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn month_hold(&self, month: ArchiveMonth) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT to_char(hold_until, 'YYYY-MM-DD') FROM event_archive_holds \
                 WHERE month = to_date($1, 'YYYY-MM-DD')",
                &[&month.first_day()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }
}
