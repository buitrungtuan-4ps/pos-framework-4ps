// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rollup kept in rows ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)):
//! a head per store with the cursor in its own column, a row per business day, and a row per kept
//! bill or order.
//!
//! This adapter keeps only the SQL and deals in JSON text; `pos-cloud-reports` decides what each row holds. Every statement names the tenant and
//! the store, so it can only touch the caller's own rows.

use deadpool_postgres::Pool;
use pos_ports::PortError;
use pos_ports::event_store::LogPosition;
use pos_proto::ids::{StoreId, TenantId};
use tokio_postgres::Transaction;

use crate::event_archive::DETACHED_MONTHS;
use crate::log_position;
use crate::store::{pool_unavailable, unavailable, window_total};

/// The rollup read model over a shared pool. Built by [`PostgresStore::rollups`](crate::PostgresStore::rollups).
#[derive(Clone, Debug)]
pub struct PostgresRollups {
    pub(crate) pool: Pool,
}

/// One `rollup_days` row: a business date and each report's figures, as JSON text, where it has any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RollupDayText {
    /// `YYYY-MM-DD`.
    pub business_date: String,
    /// The day's activity counts.
    pub activity: Option<String>,
    /// The day's revenue.
    pub revenue: Option<String>,
    /// The day's cash.
    pub cash: Option<String>,
    /// The day's delivery vendors.
    pub vendors: Option<String>,
}

/// One `rollup_kept` row: a bill or an order a later event may still correct.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RollupKeptText {
    /// `BILL` or `ORDER`.
    pub kind: String,
    /// The bill's or the order's id.
    pub kept_id: String,
    /// The business date it belongs to, `YYYY-MM-DD`: what retention deletes by.
    pub business_date: String,
    /// What is kept, as JSON text.
    pub value: String,
}

/// A store, the position its reports are counted up to, and up to when it has reported.
pub type HeadPosition = ((TenantId, StoreId), (u64, Option<i64>));

/// Which report's column of `rollup_days` a read selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollupDayColumn {
    /// `activity`.
    Activity,
    /// `revenue`.
    Revenue,
    /// `cash`.
    Cash,
    /// `vendors`.
    Vendors,
}

/// What one projector pass writes: the new cursor and head, and each row it inserted, changed or
/// deleted. Applied in one transaction by [`PostgresRollups::write_rows`].
#[derive(Debug, Clone)]
pub struct RollupRowsWrite {
    /// The cursor the pass loaded, or `None` where the store had no head row yet. The write
    /// conflicts unless the head still holds it, so two writers cannot both advance one store.
    pub loaded_cursor: Option<LogPosition>,
    /// The cursor after the pass.
    pub cursor: LogPosition,
    /// The head after the pass, as JSON text.
    pub head: String,
    /// Day rows the pass created.
    pub days_inserted: Vec<RollupDayText>,
    /// Day rows the pass loaded and changed.
    pub days_updated: Vec<RollupDayText>,
    /// Kept rows the pass created.
    pub kept_inserted: Vec<RollupKeptText>,
    /// Kept rows the pass loaded and changed.
    pub kept_updated: Vec<RollupKeptText>,
    /// Kept rows the pass loaded and let go, as `(kind, kept_id)`.
    pub kept_deleted: Vec<(String, String)>,
    /// The ids the pass counted, by the UTC day inside them, 16 bytes each (ADR-0384).
    pub folded_ids: Vec<(i32, Vec<u8>)>,
    /// The day whose rows of ids are joined, if the pass counted the first event of a later one.
    pub packed_day: Option<i32>,
}

/// Why [`PostgresRollups::write_rows`] wrote nothing.
#[derive(Debug)]
pub enum RollupWriteError {
    /// A row the pass created exists already, or the head no longer holds the loaded cursor: the
    /// pass worked from a partial or stale view and must be redone.
    Conflict(&'static str),
    /// The database failed.
    Port(PortError),
}

impl From<PortError> for RollupWriteError {
    fn from(error: PortError) -> Self {
        Self::Port(error)
    }
}

impl From<tokio_postgres::Error> for RollupWriteError {
    fn from(error: tokio_postgres::Error) -> Self {
        Self::Port(unavailable(error))
    }
}

pub(crate) const DAY_COLUMNS: &str = "business_date::text, activity::text, revenue::text, cash::text, \
                           vendors::text";

pub(crate) fn day_of(row: &tokio_postgres::Row) -> RollupDayText {
    RollupDayText {
        business_date: row.get(0),
        activity: row.get(1),
        revenue: row.get(2),
        cash: row.get(3),
        vendors: row.get(4),
    }
}

/// What one store took over a window, in one currency's minor units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreRevenueRow {
    /// The store.
    pub store_id: String,
    /// Its name.
    pub name: String,
    /// The currency of `net`, empty for a store that settled nothing.
    pub currency_code: String,
    /// Settled bills.
    pub bills: i64,
    /// What guests owed on them.
    pub net: i64,
}

/// `totals`: each active store's bills and takings per currency, over the newest `$4` of its days
/// between `$2` and `$3`.
const STORE_REVENUE: &str = "WITH dated AS ( \
         SELECT store_id, revenue, \
                row_number() OVER (PARTITION BY store_id ORDER BY business_date DESC) AS newest \
         FROM rollup_days \
         WHERE tenant_id = $1 AND revenue IS NOT NULL \
           AND ($2::text IS NULL OR business_date >= $2::text::date) \
           AND ($3::text IS NULL OR business_date <= $3::text::date) \
     ), days AS ( \
         SELECT store_id, day.currency_code, day.bills, day.net \
         FROM dated, jsonb_to_record(revenue) AS day(currency_code text, bills bigint, net bigint) \
         WHERE newest <= $4 AND day.currency_code <> '' \
     ), totals AS ( \
         SELECT s.store_id, s.name, COALESCE(d.currency_code, '') AS currency_code, \
                COALESCE(sum(d.bills), 0)::bigint AS bills, COALESCE(sum(d.net), 0)::bigint AS net \
         FROM stores s LEFT JOIN days d ON d.store_id = s.store_id \
         WHERE s.tenant_id = $1 AND s.status = 'active' \
         GROUP BY s.store_id, s.name, d.currency_code \
     )";

impl PostgresRollups {
    /// Where the store's cursor stands, or `None` where it has no head row yet. Reads no JSON.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn head_cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<LogPosition>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT cursor_position, cursor_event_id FROM rollup_heads WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        row.map_or(Ok(None), |row| log_position::read(row.get(0), row.get(1)))
    }

    /// How far every store's reports have been counted, and up to when it has reported: its tenant, itself,
    /// the position and the time. Four reads a second come here while a console is open, so it reads plain
    /// columns alone.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn head_positions(&self) -> Result<Vec<HeadPosition>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, r.cursor_position, l.all_sent_until \
                 FROM rollup_heads r LEFT JOIN store_liveness l USING (tenant_id, store_id)",
                &[],
            )
            .await
            .map_err(unavailable)?;
        // Every row was written from ids, so none is left out in practice.
        Ok(rows
            .iter()
            .filter_map(|row| {
                let key = (
                    row.get::<_, &str>(0).parse().ok()?,
                    row.get::<_, &str>(1).parse().ok()?,
                );
                Some((key, (u64::try_from(row.get::<_, i64>(2)).ok()?, row.get(3))))
            })
            .collect())
    }

    /// The store's head as JSON text, or `None` where it has no head row yet.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_head(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT head::text FROM rollup_heads \
                 WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// The store's day rows on `dates`, or every one of them where `dates` is `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        dates: Option<&[String]>,
    ) -> Result<Vec<RollupDayText>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let (tenant, store) = (tenant.to_string(), store_id.to_string());
        let rows = if let Some(dates) = dates {
            let sql = format!(
                "SELECT {DAY_COLUMNS} FROM rollup_days WHERE tenant_id = $1 AND store_id = $2 \
                 AND business_date = ANY($3::text[]::date[])"
            );
            connection.query(&sql, &[&tenant, &store, &dates]).await
        } else {
            let sql = format!(
                "SELECT {DAY_COLUMNS} FROM rollup_days WHERE tenant_id = $1 AND store_id = $2"
            );
            connection.query(&sql, &[&tenant, &store]).await
        }
        .map_err(unavailable)?;
        Ok(rows.iter().map(day_of).collect())
    }

    /// The store's kept rows named by `(kind, kept_id)`, or every one of them where `keys` is
    /// `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        keys: Option<&[(String, String)]>,
    ) -> Result<Vec<RollupKeptText>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let (tenant, store) = (tenant.to_string(), store_id.to_string());
        let select = "SELECT kind, kept_id, business_date::text, value::text FROM rollup_kept \
                      WHERE tenant_id = $1 AND store_id = $2";
        let rows = match keys {
            Some(keys) => {
                let (kinds, ids): (Vec<&str>, Vec<&str>) = keys
                    .iter()
                    .map(|(kind, id)| (kind.as_str(), id.as_str()))
                    .unzip();
                let sql = format!(
                    "{select} AND (kind, kept_id) IN \
                     (SELECT * FROM unnest($3::text[], $4::text[]))"
                );
                connection
                    .query(&sql, &[&tenant, &store, &kinds, &ids])
                    .await
            }
            None => connection.query(select, &[&tenant, &store]).await,
        }
        .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| RollupKeptText {
                kind: row.get(0),
                kept_id: row.get(1),
                business_date: row.get(2),
                value: row.get(3),
            })
            .collect())
    }

    /// The ids counted on each of `days`, 16 bytes each: one entry per row, so a day may come more than
    /// once.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_folded(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        days: &[i32],
    ) -> Result<Vec<(i32, Vec<u8>)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT id_day, event_ids FROM rollup_folded \
                 WHERE tenant_id = $1 AND store_id = $2 AND id_day = ANY($3)",
                &[&tenant.to_string(), &store_id.to_string(), &days],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }

    /// Applies one pass's rows and cursor together, or nothing.
    ///
    /// # Errors
    ///
    /// [`RollupWriteError::Conflict`] if the head no longer holds the loaded cursor or a row the pass
    /// created exists already; [`RollupWriteError::Port`] if the database fails. Either way nothing
    /// is written.
    pub async fn write_rows(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        write: &RollupRowsWrite,
    ) -> Result<(), RollupWriteError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await?;
        let key = [tenant.to_string(), store_id.to_string()];
        write_head(&transaction, &key, write).await?;
        write_days(&transaction, &key, write).await?;
        write_kept(&transaction, &key, write).await?;
        write_folded(&transaction, &key, write).await?;
        transaction.commit().await?;
        Ok(())
    }

    /// The store's days with figures in `column` between `from` and `to` (inclusive, either open),
    /// the newest `limit` of them, oldest first: each day and its figures as JSON text.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn read_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: RollupDayColumn,
        (from, to): (Option<&str>, Option<&str>),
        limit: i64,
    ) -> Result<Vec<(String, String)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let name = column_name(column);
        let sql = format!(
            "SELECT business_date::text, {name}::text FROM rollup_days \
             WHERE tenant_id = $1 AND store_id = $2 AND {name} IS NOT NULL \
             AND ($3::text IS NULL OR business_date >= $3::text::date) \
             AND ($4::text IS NULL OR business_date <= $4::text::date) \
             ORDER BY business_date DESC LIMIT $5"
        );
        let rows = connection
            .query(
                &sql,
                &[
                    &tenant.to_string(),
                    &store_id.to_string(),
                    &from,
                    &to,
                    &limit,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .rev()
            .map(|row| (row.get(0), row.get(1)))
            .collect())
    }

    /// What each of the tenant's active stores took between `from` and `to` (inclusive, either
    /// open) over the newest `days` of its trading days there, the highest first, and how many
    /// rows there are. A store that took nothing is a row of zeros, and one that traded in two
    /// currencies is a row for each: amounts of two currencies are never added up.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn revenue_by_store(
        &self,
        tenant: TenantId,
        (from, to, days): (Option<&str>, Option<&str>, i64),
        (limit, offset): (i64, i64),
    ) -> Result<(Vec<StoreRevenueRow>, i64), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let tenant = tenant.to_string();
        let rows = connection
            .query(
                &format!(
                    "{STORE_REVENUE} SELECT store_id, name, currency_code, bills, net, \
                     count(*) OVER() FROM totals \
                     ORDER BY net DESC, name, store_id, currency_code LIMIT $5 OFFSET $6"
                ),
                &[&tenant, &from, &to, &days, &limit, &offset],
            )
            .await
            .map_err(unavailable)?;
        let total = window_total(
            &connection,
            &rows,
            &format!("{STORE_REVENUE} SELECT count(*) FROM totals"),
            &[&tenant, &from, &to, &days],
        )
        .await?;
        let read = |row: &tokio_postgres::Row| StoreRevenueRow {
            store_id: row.get(0),
            name: row.get(1),
            currency_code: row.get(2),
            bills: row.get(3),
            net: row.get(4),
        };
        Ok((rows.iter().map(read).collect(), total))
    }

    /// The store's newest business date with figures in `column`, if any.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn newest_day(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: RollupDayColumn,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let name = column_name(column);
        let sql = format!(
            "SELECT max(business_date)::text FROM rollup_days \
             WHERE tenant_id = $1 AND store_id = $2 AND {name} IS NOT NULL"
        );
        let row = connection
            .query_one(&sql, &[&tenant.to_string(), &store_id.to_string()])
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Deletes the store's kept rows more than `keep_days` business days older than its newest day
    /// row that were not written in the last `keep_days` days either, and says how many went. A box
    /// that sends old bills sends their voids after them (ADR-0384 decision 8). A store with no day row keeps everything.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn prune_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        keep_days: u32,
    ) -> Result<u64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let days = i32::try_from(keep_days).unwrap_or(i32::MAX);
        connection
            .execute(
                "DELETE FROM rollup_kept WHERE tenant_id = $1 AND store_id = $2 \
                 AND business_date < (SELECT max(business_date) FROM rollup_days \
                     WHERE tenant_id = $1 AND store_id = $2) - $3::int \
                 AND update_time < now() - make_interval(days => $3)",
                &[&tenant.to_string(), &store_id.to_string(), &days],
            )
            .await
            .map_err(unavailable)
    }
}

impl PostgresRollups {
    /// Empties the store's rollup, so the next pass folds its log from the start, and says whether it
    /// did. `false`, with nothing changed, where events of the store are out of the log and a rebuild
    /// would lose their days
    /// ([ADR-0357](../../../../docs/adr/0357-the-rollup-reset-empties-the-stores-rows.md)).
    ///
    /// The head goes first: a pass at work takes that row to write, so it finds it gone and conflicts.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached; nothing is then changed.
    pub async fn reset(&self, tenant: TenantId, store_id: StoreId) -> Result<bool, PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let (tenant, store) = (tenant.to_string(), store_id.to_string());
        let out_of_the_log: bool = transaction
            .query_one(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM event_archive_runs r WHERE r.store_id = $1 \
                        AND (r.deleted_time_ms IS NOT NULL OR NOT EXISTS ( \
                            SELECT 1 FROM event_archive_holds h WHERE h.month = r.month \
                              AND h.restored_time_ms IS NOT NULL \
                              AND h.hold_until > (now() AT TIME ZONE 'utc')::date))) \
                     OR EXISTS (SELECT 1 {DETACHED_MONTHS})"
                ),
                &[&store],
            )
            .await
            .map_err(unavailable)?
            .get(0);
        if out_of_the_log {
            return Ok(false);
        }
        for table in [
            "rollup_heads",
            "rollup_days",
            "rollup_kept",
            "rollup_folded",
            "rollup_differences",
        ] {
            transaction
                .execute(
                    &format!("DELETE FROM {table} WHERE tenant_id = $1 AND store_id = $2"),
                    &[&tenant, &store],
                )
                .await
                .map_err(unavailable)?;
        }
        transaction.commit().await.map_err(unavailable)?;
        Ok(true)
    }
}

const fn column_name(column: RollupDayColumn) -> &'static str {
    match column {
        RollupDayColumn::Activity => "activity",
        RollupDayColumn::Revenue => "revenue",
        RollupDayColumn::Cash => "cash",
        RollupDayColumn::Vendors => "vendors",
    }
}

async fn write_head(
    transaction: &Transaction<'_>,
    [tenant, store]: &[String; 2],
    write: &RollupRowsWrite,
) -> Result<(), RollupWriteError> {
    let (position, event_id) = log_position::columns(write.cursor);
    let written = match write.loaded_cursor.map(log_position::columns) {
        None => {
            transaction
                .execute(
                    "INSERT INTO rollup_heads (tenant_id, store_id, cursor_position, cursor_event_id, head) \
                     VALUES ($1, $2, $3, $4, $5::text::jsonb) ON CONFLICT DO NOTHING",
                    &[tenant, store, &position, &event_id, &write.head],
                )
                .await?
        }
        Some((loaded_position, loaded_event_id)) => {
            transaction
                .execute(
                    "UPDATE rollup_heads SET cursor_position = $3, cursor_event_id = $4, \
                     head = $5::text::jsonb, update_time = now() \
                     WHERE tenant_id = $1 AND store_id = $2 \
                     AND cursor_position = $6 AND cursor_event_id = $7",
                    &[
                        tenant,
                        store,
                        &position,
                        &event_id,
                        &write.head,
                        &loaded_position,
                        &loaded_event_id,
                    ],
                )
                .await?
        }
    };
    if written == 1 {
        Ok(())
    } else {
        Err(RollupWriteError::Conflict(
            "the head no longer holds the loaded cursor",
        ))
    }
}

/// The day rows' columns, one array each, as `unnest` takes them.
type DayArrays<'a> = (
    Vec<&'a str>,
    Vec<Option<&'a str>>,
    Vec<Option<&'a str>>,
    Vec<Option<&'a str>>,
    Vec<Option<&'a str>>,
);

fn day_arrays(days: &[RollupDayText]) -> DayArrays<'_> {
    let mut arrays = DayArrays::default();
    for day in days {
        arrays.0.push(&day.business_date);
        arrays.1.push(day.activity.as_deref());
        arrays.2.push(day.revenue.as_deref());
        arrays.3.push(day.cash.as_deref());
        arrays.4.push(day.vendors.as_deref());
    }
    arrays
}

async fn write_days(
    transaction: &Transaction<'_>,
    [tenant, store]: &[String; 2],
    write: &RollupRowsWrite,
) -> Result<(), RollupWriteError> {
    let (position, _) = log_position::columns(write.cursor);
    let unnest = "unnest($3::text[], $4::text[], $5::text[], $6::text[], $7::text[]) \
                  AS u(d, a, r, c, v)";
    if !write.days_inserted.is_empty() {
        let days = day_arrays(&write.days_inserted);
        let sql = format!(
            "INSERT INTO rollup_days (tenant_id, store_id, business_date, activity, revenue, cash, \
                 vendors, written_position) \
             SELECT $1, $2, d::date, a::jsonb, r::jsonb, c::jsonb, v::jsonb, $8 FROM {unnest} \
             ON CONFLICT DO NOTHING"
        );
        let inserted = transaction
            .execute(
                &sql,
                &[
                    tenant, store, &days.0, &days.1, &days.2, &days.3, &days.4, &position,
                ],
            )
            .await?;
        if usize::try_from(inserted).ok() != Some(days.0.len()) {
            return Err(RollupWriteError::Conflict(
                "a day row the pass did not load exists",
            ));
        }
    }
    if !write.days_updated.is_empty() {
        let days = day_arrays(&write.days_updated);
        let sql = format!(
            "UPDATE rollup_days AS t SET activity = u.a::jsonb, revenue = u.r::jsonb, \
             cash = u.c::jsonb, vendors = u.v::jsonb, written_position = $8, to_check = true \
             FROM {unnest} \
             WHERE t.tenant_id = $1 AND t.store_id = $2 AND t.business_date = u.d::date"
        );
        transaction
            .execute(
                &sql,
                &[
                    tenant, store, &days.0, &days.1, &days.2, &days.3, &days.4, &position,
                ],
            )
            .await?;
    }
    Ok(())
}

/// The kept rows' columns, one array each, as `unnest` takes them.
type KeptArrays<'a> = (Vec<&'a str>, Vec<&'a str>, Vec<&'a str>, Vec<&'a str>);

fn kept_arrays(kept: &[RollupKeptText]) -> KeptArrays<'_> {
    let mut arrays = KeptArrays::default();
    for row in kept {
        arrays.0.push(&row.kind);
        arrays.1.push(&row.kept_id);
        arrays.2.push(&row.business_date);
        arrays.3.push(&row.value);
    }
    arrays
}

async fn write_kept(
    transaction: &Transaction<'_>,
    [tenant, store]: &[String; 2],
    write: &RollupRowsWrite,
) -> Result<(), RollupWriteError> {
    let unnest = "unnest($3::text[], $4::text[], $5::text[], $6::text[]) AS u(k, i, d, v)";
    if !write.kept_deleted.is_empty() {
        let (kinds, ids): (Vec<&str>, Vec<&str>) = write
            .kept_deleted
            .iter()
            .map(|(kind, id)| (kind.as_str(), id.as_str()))
            .unzip();
        transaction
            .execute(
                "DELETE FROM rollup_kept WHERE tenant_id = $1 AND store_id = $2 AND \
                 (kind, kept_id) IN (SELECT * FROM unnest($3::text[], $4::text[]))",
                &[tenant, store, &kinds, &ids],
            )
            .await?;
    }
    if !write.kept_updated.is_empty() {
        let (k, i, d, v) = kept_arrays(&write.kept_updated);
        let sql = format!(
            "UPDATE rollup_kept AS t SET business_date = u.d::date, value = u.v::jsonb, update_time = now() \
             FROM {unnest} WHERE t.tenant_id = $1 AND t.store_id = $2 \
             AND t.kind = u.k AND t.kept_id = u.i"
        );
        transaction
            .execute(&sql, &[tenant, store, &k, &i, &d, &v])
            .await?;
    }
    if !write.kept_inserted.is_empty() {
        let (k, i, d, v) = kept_arrays(&write.kept_inserted);
        let sql = format!(
            "INSERT INTO rollup_kept (tenant_id, store_id, kind, kept_id, business_date, value) \
             SELECT $1, $2, k, i, d::date, v::jsonb FROM {unnest} ON CONFLICT DO NOTHING"
        );
        let inserted = transaction
            .execute(&sql, &[tenant, store, &k, &i, &d, &v])
            .await?;
        if usize::try_from(inserted).ok() != Some(k.len()) {
            return Err(RollupWriteError::Conflict(
                "a kept row the pass did not load exists",
            ));
        }
    }
    Ok(())
}

/// The most bytes of ids one row holds: 4,096 ids.
const FOLDED_ROW_BYTES: i32 = 65_536;
/// How many rows that are not full a day may have before they are joined.
const FOLDED_LOOSE_ROWS: i64 = 256;

/// Adds the pass's ids, and joins the rows of a day that ended or has gathered many. The count matters by
/// itself: a box with its clock ahead mints ids of one day until time passes it, so that day never ends.
async fn write_folded(
    transaction: &Transaction<'_>,
    [tenant, store]: &[String; 2],
    write: &RollupRowsWrite,
) -> Result<(), RollupWriteError> {
    let (days, ids): (Vec<i32>, Vec<&[u8]>) = write
        .folded_ids
        .iter()
        .map(|(day, ids)| (*day, ids.as_slice()))
        .unzip();
    let mut full: Vec<i32> = write.packed_day.into_iter().collect();
    if !days.is_empty() {
        transaction
            .execute(
                "INSERT INTO rollup_folded (tenant_id, store_id, id_day, event_ids) \
                 SELECT $1, $2, d, i FROM unnest($3::int[], $4::bytea[]) AS u(d, i)",
                &[tenant, store, &days, &ids],
            )
            .await?;
        let gathered = transaction
            .query(
                "SELECT id_day FROM rollup_folded \
                 WHERE tenant_id = $1 AND store_id = $2 AND id_day = ANY($3) \
                 AND octet_length(event_ids) < $4 GROUP BY id_day HAVING count(*) > $5",
                &[tenant, store, &days, &FOLDED_ROW_BYTES, &FOLDED_LOOSE_ROWS],
            )
            .await?;
        full.extend(gathered.iter().map(|row| row.get::<_, i32>(0)));
    }
    if !full.is_empty() {
        transaction
            .execute(
                "WITH taken AS (DELETE FROM rollup_folded \
                     WHERE tenant_id = $1 AND store_id = $2 AND id_day = ANY($3) \
                     AND octet_length(event_ids) < $4 RETURNING id_day, row_id, event_ids), \
                 joined AS (SELECT id_day, string_agg(event_ids, ''::bytea ORDER BY row_id) AS ids \
                     FROM taken GROUP BY id_day) \
                 INSERT INTO rollup_folded (tenant_id, store_id, id_day, event_ids) \
                 SELECT $1, $2, id_day, substring(ids FROM start FOR $4) \
                 FROM joined, generate_series(1, octet_length(ids), $4) AS start",
                &[tenant, store, &full, &FOLDED_ROW_BYTES],
            )
            .await?;
    }
    Ok(())
}
