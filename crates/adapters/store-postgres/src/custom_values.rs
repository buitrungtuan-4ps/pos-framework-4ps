// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's custom-value table over PostgreSQL
//! ([ADR-0194](../../../../docs/adr/0194-custom-data-is-declared-and-personal-fields-are-kept-apart.md)
//! decision 3, migration 0092).
//!
//! The adapter keeps only the SQL. `pos-cloud-reports` folds the events and implements its
//! `CustomValueStore` seam over this type, handing it rows as plain text and JSON, so no
//! reporting type leaks into the adapter. A page of writes and the store's cursor commit in one
//! transaction, so an event is folded exactly once.

use deadpool_postgres::Pool;

use pos_ports::PortError;
use pos_ports::event_store::LogPosition;
use pos_proto::ids::{StoreId, TenantId};

use crate::log_position;
use crate::store::{pool_unavailable, unavailable};

/// One write to the table, in the order a page's events made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomValueWrite {
    /// Insert or replace the row for an object and field.
    Upsert {
        /// The object's or record's id.
        object_id: String,
        /// The field's id.
        custom_field_id: String,
        /// The existing object's kind, for a field on an existing object.
        object: Option<String>,
        /// The object type, for a field of a record.
        object_type_id: Option<String>,
        /// The typed value, as JSON.
        value_json: String,
        /// The object's personal record, if it has one.
        subject_id: Option<String>,
        /// The package version the value follows.
        package_version_id: String,
        /// When the value was set, in Unix milliseconds.
        update_time_ms: i64,
    },
    /// Delete the row for an object and field: its value was cleared.
    Delete {
        /// The object's or record's id.
        object_id: String,
        /// The field's id.
        custom_field_id: String,
    },
    /// The store's events name this subject (migration 0093): a row if it has none yet.
    Subject {
        /// The subject's id.
        subject_id: String,
        /// When the store first named it, in Unix milliseconds.
        first_time_ms: i64,
    },
    /// The store answered a request to erase this subject (ADR-0359): its row's answer, and its
    /// `masked_time` where the store masked it, if not set already.
    SubjectAnswered {
        /// The subject's id.
        subject_id: String,
        /// What the store did, as its wire token, or `None` where it did not say.
        answer: Option<String>,
        /// Whether a record is masked at the store.
        masked: bool,
        /// When the store answered, or masked the record, in Unix milliseconds.
        time_ms: i64,
    },
}

/// One store's row for one subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubjectHolderRow {
    /// The store.
    pub store_id: String,
    /// When it masked the subject, in Unix milliseconds, or `None` while it has not.
    pub masked_time_ms: Option<i64>,
    /// Whether anything but a request names the subject at this store.
    pub named: bool,
    /// What the store last answered, as its wire token, if it said.
    pub answer: Option<String>,
    /// When it last answered, in Unix milliseconds, or `None` while a request waits or none was made.
    pub answer_time_ms: Option<i64>,
}

/// The most stores [`PostgresCustomValues::subject_holders`] returns for one subject.
pub const SUBJECT_HOLDERS_MAX: i64 = 64;

/// The custom-value table over a shared pool. Built by
/// [`PostgresStore::custom_values`](crate::PostgresStore::custom_values).
#[derive(Clone, Debug)]
pub struct PostgresCustomValues {
    pool: Pool,
}

impl PostgresCustomValues {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Where the last event folded for a store stands in the log, or `None` before the first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<LogPosition>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT position, event_id FROM custom_value_cursors WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        row.map_or(Ok(None), |row| log_position::read(row.get(0), row.get(1)))
    }

    /// Applies `writes` in order and moves the store's cursor to `cursor`, in one transaction.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or a statement fails; nothing
    /// is then written.
    pub async fn apply(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        writes: &[CustomValueWrite],
        cursor: LogPosition,
    ) -> Result<(), PortError> {
        let tenant = tenant.to_string();
        let store = store_id.to_string();
        let (position, event_id) = log_position::columns(cursor);
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        for write in writes {
            match write {
                CustomValueWrite::Upsert {
                    object_id,
                    custom_field_id,
                    object,
                    object_type_id,
                    value_json,
                    subject_id,
                    package_version_id,
                    update_time_ms,
                } => {
                    transaction
                        .execute(
                            "INSERT INTO custom_values (tenant_id, store_id, object_id, \
                             custom_field_id, object, object_type_id, value, subject_id, \
                             package_version_id, update_time) \
                             VALUES ($1, $2, $3, $4, $5, $6, $7::text::jsonb, $8, $9, \
                             to_timestamp($10::bigint::double precision / 1000.0)) \
                             ON CONFLICT (tenant_id, store_id, object_id, custom_field_id) \
                             DO UPDATE SET object = EXCLUDED.object, \
                             object_type_id = EXCLUDED.object_type_id, value = EXCLUDED.value, \
                             subject_id = EXCLUDED.subject_id, \
                             package_version_id = EXCLUDED.package_version_id, \
                             update_time = EXCLUDED.update_time",
                            &[
                                &tenant,
                                &store,
                                object_id,
                                custom_field_id,
                                object,
                                object_type_id,
                                value_json,
                                subject_id,
                                package_version_id,
                                update_time_ms,
                            ],
                        )
                        .await
                        .map_err(unavailable)?;
                }
                CustomValueWrite::Subject { .. } | CustomValueWrite::SubjectAnswered { .. } => {
                    write_subject(&transaction, &tenant, &store, write).await?;
                }
                CustomValueWrite::Delete {
                    object_id,
                    custom_field_id,
                } => {
                    transaction
                        .execute(
                            "DELETE FROM custom_values WHERE tenant_id = $1 AND store_id = $2 \
                             AND object_id = $3 AND custom_field_id = $4",
                            &[&tenant, &store, object_id, custom_field_id],
                        )
                        .await
                        .map_err(unavailable)?;
                }
            }
        }
        transaction
            .execute(
                "INSERT INTO custom_value_cursors (tenant_id, store_id, position, event_id) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT (tenant_id, store_id) \
                 DO UPDATE SET position = EXCLUDED.position, event_id = EXCLUDED.event_id, \
                 update_time = now()",
                &[&tenant, &store, &position, &event_id],
            )
            .await
            .map_err(unavailable)?;
        transaction.commit().await.map_err(unavailable)
    }

    /// The stores whose events name `subject_id`, the store the cloud kept it for (a delivery order's
    /// recipient, ADR-0215), and those asked by name to erase it (ADR-0359), each with its answer. At
    /// most [`SUBJECT_HOLDERS_MAX`], by store id.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn subject_holders(
        &self,
        tenant: TenantId,
        subject_id: &str,
    ) -> Result<Vec<SubjectHolderRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT store_id, (extract(epoch FROM masked_time) * 1000)::bigint, named, answer, \
                 (extract(epoch FROM answer_time) * 1000)::bigint \
                 FROM custom_subjects WHERE tenant_id = $1 AND subject_id = $2 \
                 UNION \
                 SELECT kept.store_id, NULL::bigint, true, NULL::text, NULL::bigint \
                 FROM subjects kept \
                 WHERE kept.tenant_id = $1 AND kept.subject_id = $2 \
                 AND kept.store_id IS NOT NULL AND NOT EXISTS ( \
                     SELECT 1 FROM custom_subjects held WHERE held.tenant_id = $1 \
                     AND held.store_id = kept.store_id AND held.subject_id = $2) \
                 ORDER BY store_id LIMIT $3",
                &[&tenant.to_string(), &subject_id, &SUBJECT_HOLDERS_MAX],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| SubjectHolderRow {
                store_id: row.get(0),
                masked_time_ms: row.get(1),
                named: row.get(2),
                answer: row.get(3),
                answer_time_ms: row.get(4),
            })
            .collect())
    }

    /// Records that a store of the tenant is asked to erase `subject_id`, and drops what it answered
    /// to an earlier request (ADR-0359 decision 2). A store the subject is masked at keeps its answer.
    /// Returns whether the tenant has the store; nothing is written where it does not.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn request_erasure(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        subject_id: &str,
        asked_ms: i64,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let (tenant, store) = (tenant.to_string(), store_id.to_string());
        let known = connection
            .query_opt(
                "SELECT 1 FROM stores WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant, &store],
            )
            .await
            .map_err(unavailable)?;
        if known.is_none() {
            return Ok(false);
        }
        connection
            .execute(
                "INSERT INTO custom_subjects AS asked (tenant_id, store_id, subject_id, first_time, \
                 named) SELECT $1, $2, $3, to_timestamp($4::bigint::double precision / 1000.0), \
                 EXISTS (SELECT 1 FROM subjects WHERE tenant_id = $1 AND store_id = $2 \
                 AND subject_id = $3) \
                 ON CONFLICT (tenant_id, store_id, subject_id) \
                 DO UPDATE SET answer = NULL, answer_time = NULL WHERE asked.masked_time IS NULL",
                &[&tenant, &store, &subject_id, &asked_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(true)
    }

    /// Which of `subject_ids` one store has answered for, and no request waits on.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn answered_among(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        subject_ids: &[String],
    ) -> Result<Vec<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT subject_id FROM custom_subjects WHERE tenant_id = $1 AND store_id = $2 \
                 AND subject_id = ANY($3) AND answer_time IS NOT NULL",
                &[&tenant.to_string(), &store_id.to_string(), &subject_ids],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    /// Counts the objects of one store holding each value of `custom_field_id`, the most first, at
    /// most `limit` groups.
    ///
    /// `object` (an existing object's kind token) or `object_type_id` names what is counted; a
    /// `filter` keeps only the objects whose filter field's value contains the given JSON. Returns
    /// each group's value as JSON text and its count. It reads no `subject_id`: a report counts
    /// values, never people.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn summary(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        scope: &SummaryScope,
        limit: i64,
    ) -> Result<Vec<(String, i64)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT v.value::text, count(*) FROM custom_values v \
                 WHERE v.tenant_id = $1 AND v.store_id = $2 AND v.custom_field_id = $3 \
                 AND (v.object = $4 OR v.object_type_id = $5) \
                 AND ($6::text IS NULL OR EXISTS (SELECT 1 FROM custom_values f \
                     WHERE f.tenant_id = v.tenant_id AND f.store_id = v.store_id \
                     AND f.object_id = v.object_id AND f.custom_field_id = $6 \
                     AND f.value @> $7::text::jsonb)) \
                 GROUP BY v.value ORDER BY count(*) DESC, v.value::text LIMIT $8",
                &[
                    &tenant.to_string(),
                    &store_id.to_string(),
                    &scope.custom_field_id,
                    &scope.object,
                    &scope.object_type_id,
                    &scope.filter_field_id,
                    &scope.filter_json,
                    &limit,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }
}

/// One write to `custom_subjects` (migration 0093), inside the page's transaction.
async fn write_subject(
    transaction: &deadpool_postgres::Transaction<'_>,
    tenant: &String,
    store: &String,
    write: &CustomValueWrite,
) -> Result<(), PortError> {
    match write {
        CustomValueWrite::Subject {
            subject_id,
            first_time_ms,
        } => {
            transaction
                .execute(
                    "INSERT INTO custom_subjects (tenant_id, store_id, subject_id, \
                     first_time) VALUES ($1, $2, $3, \
                     to_timestamp($4::bigint::double precision / 1000.0)) \
                     ON CONFLICT (tenant_id, store_id, subject_id) DO UPDATE SET named = true",
                    &[tenant, store, subject_id, first_time_ms],
                )
                .await
                .map_err(unavailable)?;
        }
        CustomValueWrite::SubjectAnswered {
            subject_id,
            answer,
            masked,
            time_ms,
        } => {
            // An update, never an insert: an answer about a subject nothing names and nobody asked for
            // makes no row, so it cannot read as one the store held.
            transaction
                .execute(
                    "UPDATE custom_subjects SET answer = $4, \
                     answer_time = to_timestamp($5::bigint::double precision / 1000.0), \
                     masked_time = CASE WHEN $6 THEN COALESCE(masked_time, \
                     to_timestamp($5::bigint::double precision / 1000.0)) ELSE masked_time END \
                     WHERE tenant_id = $1 AND store_id = $2 AND subject_id = $3",
                    &[tenant, store, subject_id, answer, time_ms, masked],
                )
                .await
                .map_err(unavailable)?;
        }
        CustomValueWrite::Upsert { .. } | CustomValueWrite::Delete { .. } => {}
    }
    Ok(())
}

/// What a summary counts and groups by, as the table holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryScope {
    /// The field the objects are grouped by.
    pub custom_field_id: String,
    /// The existing object's kind, when the summary counts existing objects.
    pub object: Option<String>,
    /// The object type, when the summary counts records.
    pub object_type_id: Option<String>,
    /// The field a filter reads, if any.
    pub filter_field_id: Option<String>,
    /// The JSON the filter field's value must contain, such as `{"boolean":true}`.
    pub filter_json: Option<String>,
}
