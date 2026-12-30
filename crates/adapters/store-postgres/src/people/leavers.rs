// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Masking a person who has left
//! ([ADR-0362](../../../../../docs/adr/0362-what-is-kept-of-a-person-who-has-left.md) decisions 3 and 4).
//!
//! The name and the staff code become the person's id, in their record and, for the code, in the audit
//! entries about them, in one transaction. The id never changes, so whatever cites the person still does,
//! and a masked code is still unique within the tenant. Nothing here undoes it.

use pos_ports::PortError;

use super::PostgresPeople;
use crate::store::{pool_unavailable, unavailable};

/// How many people one transaction of the sweep masks.
const PAGE: i64 = 200;

/// Somebody archived for more than `$2` days and not masked yet.
const DUE: &str = "tenant_id = $1 AND status = 'archived' AND masked_at IS NULL \
     AND archived_at < now() - make_interval(days => $2)";

/// What masking one person found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaffErasure {
    /// The tenant has no person with that id.
    Unknown,
    /// The person has not left: only somebody archived is masked.
    StillActive,
    /// The name and the code are masked now.
    Masked,
    /// They were masked before, and nothing changed.
    AlreadyMasked,
}

/// Masks the people `ids` names, whose rows the transaction holds, and the code in the audit entries about
/// them.
async fn mask(
    transaction: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    ids: &[String],
) -> Result<(), PortError> {
    transaction
        .execute(
            "UPDATE employees SET name = id, code = id, pin_phc = NULL, masked_at = now(), \
             updated_at = now() WHERE tenant_id = $1 AND id = ANY($2)",
            &[&tenant_id, &ids],
        )
        .await
        .map_err(unavailable)?;
    transaction
        .execute(
            "UPDATE audit_log SET \
                 before = CASE WHEN before ? 'code' \
                     THEN jsonb_set(before, '{code}', to_jsonb(entity_id)) ELSE before END, \
                 after = CASE WHEN after ? 'code' \
                     THEN jsonb_set(after, '{code}', to_jsonb(entity_id)) ELSE after END \
             WHERE tenant_id = $1 AND entity_type = 'employee' AND entity_id = ANY($2) \
               AND (before ? 'code' OR after ? 'code')",
            &[&tenant_id, &ids],
        )
        .await
        .map_err(unavailable)?;
    Ok(())
}

impl PostgresPeople {
    /// Masks one archived person now.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn erase_leaver(&self, tenant_id: &str, id: &str) -> Result<StaffErasure, PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let found = transaction
            .query_opt(
                "SELECT status = 'archived', masked_at IS NOT NULL FROM employees \
                 WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        let outcome = match found.map(|row| (row.get(0), row.get(1))) {
            None => StaffErasure::Unknown,
            Some((false, _)) => StaffErasure::StillActive,
            Some((true, true)) => StaffErasure::AlreadyMasked,
            Some((true, false)) => {
                mask(&transaction, tenant_id, &[id.to_owned()]).await?;
                StaffErasure::Masked
            }
        };
        transaction.commit().await.map_err(unavailable)?;
        Ok(outcome)
    }

    /// Masks everybody the tenant archived more than `days` days ago, a page to a transaction, and
    /// answers how many.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached. What was committed stays masked, and
    /// the next call takes the rest.
    pub async fn mask_leavers(&self, tenant_id: &str, days: i32) -> Result<u64, PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let mut masked = 0_u64;
        loop {
            let transaction = connection.transaction().await.map_err(unavailable)?;
            let rows = transaction
                .query(
                    &format!(
                        "SELECT id FROM employees WHERE {DUE} \
                         ORDER BY archived_at LIMIT $3 FOR UPDATE SKIP LOCKED"
                    ),
                    &[&tenant_id, &days, &PAGE],
                )
                .await
                .map_err(unavailable)?;
            if rows.is_empty() {
                return Ok(masked);
            }
            let ids: Vec<String> = rows.iter().map(|row| row.get(0)).collect();
            mask(&transaction, tenant_id, &ids).await?;
            transaction.commit().await.map_err(unavailable)?;
            masked = masked.saturating_add(u64::try_from(ids.len()).unwrap_or(u64::MAX));
        }
    }

    /// How many people [`Self::mask_leavers`] would mask now.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn count_leavers(&self, tenant_id: &str, days: i32) -> Result<i64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                &format!("SELECT count(*) FROM employees WHERE {DUE}"),
                &[&tenant_id, &days],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Each tenant that has written `setting_key` for every store, with the value's document as JSON text.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn tenant_values(
        &self,
        setting_key: &str,
    ) -> Result<Vec<(String, String)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, doc::text FROM setting_values \
                 WHERE setting_key = $1 AND scope = 'SETTING_SCOPE_TENANT' AND scope_id = tenant_id \
                 ORDER BY tenant_id",
                &[&setting_key],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }
}
