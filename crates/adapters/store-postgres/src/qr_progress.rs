// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What staff have done with each guest's QR order, over PostgreSQL (migration 0130,
//! [ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
//! decision 2). The SQL only; `pos-cloud` implements its seam over it.

use pos_ports::PortError;

use crate::qr_guest::PostgresQrGuest;
use crate::store::{pool_unavailable, unavailable};

/// One step for one order, as the table applies it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressStepRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// The order the event names.
    pub order_id: String,
    /// What happened.
    pub step: ProgressStepKind,
    /// The store's `event_time`, in Unix milliseconds.
    pub at_ms: i64,
}

/// What happened to an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgressStepKind {
    /// A guest's order opened: its row starts.
    Opened,
    /// Staff confirmed it.
    Confirmed,
    /// Staff refused it, for this reason code.
    Refused(String),
    /// Its lines joined this order.
    Joined(String),
    /// A line of it, or of an order a guest's lines joined before this time, fired.
    Fired,
}

/// A guest order's row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgressRow {
    /// When staff confirmed it.
    pub confirmed_ms: Option<i64>,
    /// The reason code staff refused it for.
    pub refused_reason: Option<String>,
    /// When a line of it first fired.
    pub sent_ms: Option<i64>,
    /// The order its lines joined.
    pub joined_order_id: Option<String>,
    /// When they joined.
    pub joined_ms: Option<i64>,
    /// When the row last changed.
    pub updated_ms: i64,
}

/// The statement for each step: `$1` tenant, `$2` store, `$3` order, `$4` time, `$5` the reason
/// or the joined order. Each keeps a first value and never replaces it.
fn statement(step: &ProgressStepKind) -> &'static str {
    match step {
        ProgressStepKind::Opened => {
            "INSERT INTO qr_order_progress (tenant_id, store_id, order_id, updated_ms) \
             SELECT $1, $2, $3, $4 WHERE $5::text IS NULL \
             ON CONFLICT (tenant_id, store_id, order_id) DO NOTHING"
        }
        ProgressStepKind::Confirmed => {
            "UPDATE qr_order_progress SET confirmed_ms = COALESCE(confirmed_ms, $4), \
             updated_ms = GREATEST(updated_ms, $4) \
             WHERE tenant_id = $1 AND store_id = $2 AND order_id = $3 AND $5::text IS NULL"
        }
        ProgressStepKind::Refused(_) => {
            "UPDATE qr_order_progress SET refused_reason = COALESCE(refused_reason, $5), \
             updated_ms = GREATEST(updated_ms, $4) \
             WHERE tenant_id = $1 AND store_id = $2 AND order_id = $3"
        }
        ProgressStepKind::Joined(_) => {
            "UPDATE qr_order_progress SET joined_order_id = COALESCE(joined_order_id, $5), \
             joined_ms = COALESCE(joined_ms, $4), updated_ms = GREATEST(updated_ms, $4) \
             WHERE tenant_id = $1 AND store_id = $2 AND order_id = $3"
        }
        ProgressStepKind::Fired => {
            "UPDATE qr_order_progress SET sent_ms = COALESCE(sent_ms, $4), \
             updated_ms = GREATEST(updated_ms, $4) \
             WHERE tenant_id = $1 AND store_id = $2 AND $5::text IS NULL \
             AND (order_id = $3 OR (joined_order_id = $3 AND joined_ms <= $4))"
        }
    }
}

impl PostgresQrGuest {
    /// Applies `steps` in order, in one transaction.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached; nothing is kept then.
    pub async fn apply_progress(&self, steps: &[ProgressStepRow]) -> Result<(), PortError> {
        let mut connection = self.pool().get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        for step in steps {
            let detail: Option<&str> = match &step.step {
                ProgressStepKind::Refused(reason) => Some(reason),
                ProgressStepKind::Joined(into) => Some(into),
                ProgressStepKind::Opened
                | ProgressStepKind::Confirmed
                | ProgressStepKind::Fired => None,
            };
            transaction
                .execute(
                    statement(&step.step),
                    &[
                        &step.tenant_id,
                        &step.store_id,
                        &step.order_id,
                        &step.at_ms,
                        &detail,
                    ],
                )
                .await
                .map_err(unavailable)?;
        }
        transaction.commit().await.map_err(unavailable)
    }

    /// The row of `order_id` at `store_id`, or `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn progress(
        &self,
        tenant_id: &str,
        store_id: &str,
        order_id: &str,
    ) -> Result<Option<ProgressRow>, PortError> {
        let connection = self.pool().get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT confirmed_ms, refused_reason, sent_ms, joined_order_id, joined_ms, \
                 updated_ms FROM qr_order_progress \
                 WHERE tenant_id = $1 AND store_id = $2 AND order_id = $3",
                &[&tenant_id, &store_id, &order_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| ProgressRow {
            confirmed_ms: row.get(0),
            refused_reason: row.get(1),
            sent_ms: row.get(2),
            joined_order_id: row.get(3),
            joined_ms: row.get(4),
            updated_ms: row.get(5),
        }))
    }

    /// Deletes every row unchanged since before `cutoff_ms`, answering how many went.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn prune_progress(&self, cutoff_ms: i64) -> Result<u64, PortError> {
        let connection = self.pool().get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "DELETE FROM qr_order_progress WHERE updated_ms < $1",
                &[&cutoff_ms],
            )
            .await
            .map_err(unavailable)
    }
}
