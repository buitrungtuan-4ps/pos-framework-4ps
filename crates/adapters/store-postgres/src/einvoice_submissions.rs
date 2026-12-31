// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's e-invoice submissions and the feed's cursors, over PostgreSQL
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)).
//! The adapter keeps only the SQL; `pos-cloud` owns the retry rule and the states.

use deadpool_postgres::Pool;
use tokio_postgres::Row;

use pos_ports::PortError;
use pos_ports::event_store::LogPosition;

use crate::log_position;
use crate::store::{pool_unavailable, unavailable};

/// One invoice's submission, as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmissionRow {
    /// The tenant.
    pub tenant_id: String,
    /// The invoice's id.
    pub invoice_id: String,
    /// The store that issued it.
    pub store_id: String,
    /// The bill it invoices.
    pub bill_id: String,
    /// `1C26MAA/00000042`.
    pub invoice_number: String,
    /// `ORIGINAL`, `ADJUSTMENT` or `REPLACEMENT`.
    pub kind: String,
    /// The calendar date, `YYYY-MM-DD`.
    pub issued_on: String,
    /// The total in the minor unit.
    pub total_minor: i64,
    /// The currency code.
    pub currency: String,
    /// The buyer's subject id, never their details.
    pub buyer_subject_id: Option<String>,
    /// The e-invoice connection it was issued under.
    pub connection_id: Option<String>,
    /// For a correction, the invoice it corrects.
    pub corrects_invoice_number: Option<String>,
    /// `PENDING`, `RETRYING`, `SUBMITTED` or `REJECTED`.
    pub state: String,
    /// Attempts that failed.
    pub failed_attempts: i32,
    /// When it is next due, in Unix milliseconds.
    pub next_attempt_ms: i64,
    /// The provider's reference once submitted.
    pub authority_reference: Option<String>,
    /// The provider's reason for a refusal.
    pub refusal: Option<String>,
    /// When it was recorded.
    pub recorded_at_ms: i64,
    /// When it last changed.
    pub updated_at_ms: i64,
}

/// One store's invoices that are not with the provider and are near or past their deadline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverdueStore {
    /// The store.
    pub store_id: String,
    /// Invoices near or past their deadline.
    pub near: i64,
    /// Of those, the ones past it.
    pub past: i64,
    /// The oldest one's date, `YYYY-MM-DD`.
    pub earliest_issued_on: String,
}

/// What recording a submission found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordOutcome {
    /// It is now recorded.
    New,
    /// Its invoice was recorded before; nothing changed.
    Known,
    /// Another invoice of the tenant holds its number; nothing was recorded.
    NumberTaken,
}

const COLUMNS: &str = "tenant_id, invoice_id, store_id, bill_id, invoice_number, kind, issued_on, \
     total_minor, currency, buyer_subject_id, connection_id, corrects_invoice_number, state, \
     failed_attempts, next_attempt_ms, authority_reference, refusal, recorded_at_ms, updated_at_ms";

fn from_row(row: &Row) -> SubmissionRow {
    SubmissionRow {
        tenant_id: row.get(0),
        invoice_id: row.get(1),
        store_id: row.get(2),
        bill_id: row.get(3),
        invoice_number: row.get(4),
        kind: row.get(5),
        issued_on: row.get(6),
        total_minor: row.get(7),
        currency: row.get(8),
        buyer_subject_id: row.get(9),
        connection_id: row.get(10),
        corrects_invoice_number: row.get(11),
        state: row.get(12),
        failed_attempts: row.get(13),
        next_attempt_ms: row.get(14),
        authority_reference: row.get(15),
        refusal: row.get(16),
        recorded_at_ms: row.get(17),
        updated_at_ms: row.get(18),
    }
}

/// The submissions over a shared pool. Built by
/// [`PostgresStore::einvoice_submissions`](crate::PostgresStore::einvoice_submissions).
#[derive(Clone, Debug)]
pub struct PostgresEInvoiceSubmissions {
    pool: Pool,
}

impl PostgresEInvoiceSubmissions {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Where the last event of the store's log the feed has read stands.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn cursor(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<Option<LogPosition>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT position, event_id FROM einvoice_feed_cursors \
                 WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(unavailable)?;
        row.map_or(Ok(None), |row| log_position::read(row.get(0), row.get(1)))
    }

    /// Moves the store's cursor to `last`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn advance(
        &self,
        tenant_id: &str,
        store_id: &str,
        last: LogPosition,
    ) -> Result<(), PortError> {
        let (position, event_id) = log_position::columns(last);
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO einvoice_feed_cursors (tenant_id, store_id, position, event_id) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT (tenant_id, store_id) \
                 DO UPDATE SET position = EXCLUDED.position, event_id = EXCLUDED.event_id",
                &[&tenant_id, &store_id, &position, &event_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Records `row` unless its invoice is already recorded or another invoice holds its number.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn record(&self, row: &SubmissionRow) -> Result<RecordOutcome, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let inserted = connection
            .execute(
                &format!(
                    "INSERT INTO einvoice_submissions ({COLUMNS}) VALUES \
                     ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, \
                     $17, $18, $19) ON CONFLICT DO NOTHING"
                ),
                &[
                    &row.tenant_id,
                    &row.invoice_id,
                    &row.store_id,
                    &row.bill_id,
                    &row.invoice_number,
                    &row.kind,
                    &row.issued_on,
                    &row.total_minor,
                    &row.currency,
                    &row.buyer_subject_id,
                    &row.connection_id,
                    &row.corrects_invoice_number,
                    &row.state,
                    &row.failed_attempts,
                    &row.next_attempt_ms,
                    &row.authority_reference,
                    &row.refusal,
                    &row.recorded_at_ms,
                    &row.updated_at_ms,
                ],
            )
            .await
            .map_err(unavailable)?;
        if inserted == 1 {
            return Ok(RecordOutcome::New);
        }
        let known = connection
            .query_opt(
                "SELECT 1 FROM einvoice_submissions WHERE tenant_id = $1 AND invoice_id = $2",
                &[&row.tenant_id, &row.invoice_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if known.is_some() {
            RecordOutcome::Known
        } else {
            RecordOutcome::NumberTaken
        })
    }

    /// Up to `limit` submissions across the fleet that are due at `now_ms`, oldest first. A correction is
    /// not due while the invoice it corrects is still open: the provider would be asked to correct one it
    /// does not have. Nothing is due while e-invoices are held after a recovery (ADR-0388).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn due(&self, now_ms: i64, limit: i64) -> Result<Vec<SubmissionRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_submissions AS due \
                     WHERE state IN ('PENDING', 'RETRYING') AND next_attempt_ms <= $1 \
                     AND NOT EXISTS (SELECT 1 FROM einvoice_submissions AS corrected \
                         WHERE corrected.tenant_id = due.tenant_id \
                         AND corrected.invoice_number = due.corrects_invoice_number \
                         AND corrected.state IN ('PENDING', 'RETRYING')) \
                     AND NOT EXISTS (SELECT 1 FROM einvoice_hold) \
                     ORDER BY next_attempt_ms, invoice_id LIMIT $2"
                ),
                &[&now_ms, &limit],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(from_row).collect())
    }

    /// Writes a submission's outcome, and the number a vendor gave an invoice the store issued
    /// "number pending" (ADR-0251).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn settle(&self, row: &SubmissionRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE einvoice_submissions SET state = $3, failed_attempts = $4, \
                 next_attempt_ms = $5, authority_reference = $6, refusal = $7, \
                 updated_at_ms = $8, invoice_number = $9 \
                 WHERE tenant_id = $1 AND invoice_id = $2",
                &[
                    &row.tenant_id,
                    &row.invoice_id,
                    &row.state,
                    &row.failed_attempts,
                    &row.next_attempt_ms,
                    &row.authority_reference,
                    &row.refusal,
                    &row.updated_at_ms,
                    &row.invoice_number,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// A tenant's submissions, newest first, optionally of one store and only those not yet
    /// submitted, at most `limit`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn list(
        &self,
        tenant_id: &str,
        store_id: Option<&str>,
        unsubmitted_only: bool,
        limit: i64,
    ) -> Result<Vec<SubmissionRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_submissions WHERE tenant_id = $1 \
                     AND ($2::text IS NULL OR store_id = $2) \
                     AND (NOT $3 OR state <> 'SUBMITTED') \
                     ORDER BY recorded_at_ms DESC, invoice_id DESC LIMIT $4"
                ),
                &[&tenant_id, &store_id, &unsubmitted_only, &limit],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(from_row).collect())
    }

    /// One submission.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn get(
        &self,
        tenant_id: &str,
        invoice_id: &str,
    ) -> Result<Option<SubmissionRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_submissions \
                     WHERE tenant_id = $1 AND invoice_id = $2"
                ),
                &[&tenant_id, &invoice_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(from_row))
    }
}

impl PostgresEInvoiceSubmissions {
    /// The highest number the tenant recorded under `symbol`, such as `1C26MAA/00000042`, or the
    /// higher one the provider was found to hold after a recovery.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, or while e-invoices are held after a
    /// recovery (ADR-0388): the highest number here may then not be the last one given.
    pub async fn last_number(
        &self,
        tenant_id: &str,
        symbol: &str,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let prefix = format!("{symbol}/%");
        let row = connection
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM einvoice_hold), greatest( \
                     (SELECT invoice_number FROM einvoice_submissions \
                      WHERE tenant_id = $1 AND invoice_number LIKE $2 \
                      ORDER BY invoice_number DESC LIMIT 1), \
                     (SELECT last_number FROM einvoice_number_floors \
                      WHERE tenant_id = $1 AND symbol = $3))",
                &[&tenant_id, &prefix, &symbol],
            )
            .await
            .map_err(unavailable)?;
        if row.get(0) {
            return Err(crate::einvoice_hold::held());
        }
        Ok(row.get(1))
    }
}

impl PostgresEInvoiceSubmissions {
    /// The corrections recorded against the invoice numbered `number`, oldest first (then by number), at most
    /// 1,000: what the cloud reads to keep an adjustment from taking the invoice below zero.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn corrections_of(
        &self,
        tenant_id: &str,
        number: &str,
    ) -> Result<Vec<SubmissionRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_submissions \
                     WHERE tenant_id = $1 AND corrects_invoice_number = $2 \
                     ORDER BY recorded_at_ms, invoice_number LIMIT 1000"
                ),
                &[&tenant_id, &number],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(from_row).collect())
    }
}

impl PostgresEInvoiceSubmissions {
    /// The original invoice the store issued for `bill_id`, if any (ADR-0245).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn original_for_bill(
        &self,
        tenant_id: &str,
        store_id: &str,
        bill_id: &str,
    ) -> Result<Option<SubmissionRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {COLUMNS} FROM einvoice_submissions \
                     WHERE tenant_id = $1 AND store_id = $2 AND bill_id = $3 \
                     AND corrects_invoice_number IS NULL \
                     ORDER BY recorded_at_ms LIMIT 1"
                ),
                &[&tenant_id, &store_id, &bill_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(from_row))
    }
}

impl PostgresEInvoiceSubmissions {
    /// The tenant's stores with an invoice that is not submitted and is dated `near` or before, by store,
    /// counting those dated `past` or before apart. Dates are `YYYY-MM-DD`, which sort as text.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn overdue(
        &self,
        tenant_id: &str,
        near: &str,
        past: &str,
    ) -> Result<Vec<OverdueStore>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT store_id, count(*), count(*) FILTER (WHERE issued_on <= $3), \
                 min(issued_on) FROM einvoice_submissions \
                 WHERE tenant_id = $1 AND state <> 'SUBMITTED' AND issued_on <= $2 \
                 GROUP BY store_id ORDER BY store_id",
                &[&tenant_id, &near, &past],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| OverdueStore {
                store_id: row.get(0),
                near: row.get(1),
                past: row.get(2),
                earliest_issued_on: row.get(3),
            })
            .collect())
    }
}

impl crate::PostgresStore {
    /// The e-invoice submissions over this pool (ADR-0241). Here rather than in
    /// `store.rs`, which is at its size baseline.
    #[must_use]
    pub fn einvoice_submissions(&self) -> PostgresEInvoiceSubmissions {
        PostgresEInvoiceSubmissions::new(self.pool.clone())
    }
}
