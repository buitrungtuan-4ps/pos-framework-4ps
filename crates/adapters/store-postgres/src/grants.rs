// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Scoped grants and a tenant's grant resolution over PostgreSQL (migration 0118,
//! [ADR-0296](../../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)).
//!
//! SQL only, returning plain rows; `pos-cloud-people` implements its seam over these. Tenant scoping
//! is the explicit `WHERE tenant_id = $1` every cloud adapter carries, RLS the second line.

use pos_ports::PortError;

use crate::people::PostgresPeople;
use crate::store::{already_exists_or_unavailable, pool_unavailable, unavailable};

/// A grant as stored: an employee holds a role at a scope.
#[derive(Clone, Debug)]
pub struct GrantRow {
    /// The grant id (a ULID string).
    pub grant_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The employee who holds it.
    pub employee_id: String,
    /// The role it grants.
    pub role_template_id: String,
    /// `TENANT`, `COUNTRY`, `STORE_GROUP` or `STORE`.
    pub scope_kind: String,
    /// The country code, group or store; `None` for `TENANT`.
    pub scope_id: Option<String>,
    /// The admin who granted it.
    pub created_by: String,
}

/// The columns every grant read selects, in [`grant_row`]'s order.
const GRANT_COLUMNS: &str =
    "grant_id, tenant_id, principal_id, role_template_id, scope_kind, scope_id, created_by";

fn grant_row(row: &tokio_postgres::Row) -> GrantRow {
    GrantRow {
        grant_id: row.get(0),
        tenant_id: row.get(1),
        employee_id: row.get(2),
        role_template_id: row.get(3),
        scope_kind: row.get(4),
        scope_id: row.get(5),
        created_by: row.get(6),
    }
}

impl PostgresPeople {
    /// Inserts an employee's grant.
    ///
    /// # Errors
    ///
    /// [`PortError`] `already_exists` when the employee already holds the role at that scope, and
    /// `unavailable` if the database cannot be reached.
    pub async fn insert_grant(&self, grant: &GrantRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO grants (grant_id, tenant_id, principal_kind, principal_id, \
                   role_template_id, scope_kind, scope_id, created_by) \
                 VALUES ($1, $2, 'EMPLOYEE', $3, $4, $5, $6, $7)",
                &[
                    &grant.grant_id,
                    &grant.tenant_id,
                    &grant.employee_id,
                    &grant.role_template_id,
                    &grant.scope_kind,
                    &grant.scope_id,
                    &grant.created_by,
                ],
            )
            .await
            .map_err(|error| {
                already_exists_or_unavailable(error, "the employee already holds that role there")
            })?;
        Ok(())
    }

    /// The tenant's active grants, oldest first, all or one employee's.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_grants(
        &self,
        tenant_id: &str,
        employee_id: Option<&str>,
    ) -> Result<Vec<GrantRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {GRANT_COLUMNS} FROM grants \
                     WHERE tenant_id = $1 AND revoke_time IS NULL \
                       AND ($2::text IS NULL OR principal_id = $2) \
                     ORDER BY create_time, grant_id"
                ),
                &[&tenant_id, &employee_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(grant_row).collect())
    }

    /// The active grants that reach a store: its own, its groups' (membership read in the same
    /// statement), its country's when `country` is given, and the tenant's.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_grants_for_store(
        &self,
        tenant_id: &str,
        store_id: &str,
        country: Option<&str>,
    ) -> Result<Vec<GrantRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {GRANT_COLUMNS} FROM grants \
                     WHERE tenant_id = $1 AND revoke_time IS NULL AND ( \
                       scope_kind = 'TENANT' \
                       OR (scope_kind = 'STORE' AND scope_id = $2) \
                       OR (scope_kind = 'COUNTRY' AND scope_id = $3) \
                       OR (scope_kind = 'STORE_GROUP' AND scope_id IN \
                         (SELECT m.group_id FROM store_group_members m \
                           WHERE m.tenant_id = $1 AND m.store_id = $2))) \
                     ORDER BY create_time, grant_id"
                ),
                &[&tenant_id, &store_id, &country],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(grant_row).collect())
    }

    /// One active grant, or `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_grant(
        &self,
        tenant_id: &str,
        grant_id: &str,
    ) -> Result<Option<GrantRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {GRANT_COLUMNS} FROM grants \
                     WHERE tenant_id = $1 AND grant_id = $2 AND revoke_time IS NULL"
                ),
                &[&tenant_id, &grant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(grant_row))
    }

    /// Revokes an active grant, stamping who and when. Whether one was revoked.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_grant_revoked(
        &self,
        tenant_id: &str,
        grant_id: &str,
        revoked_by: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let revoked = connection
            .execute(
                "UPDATE grants SET revoke_time = now(), revoked_by = $3 \
                 WHERE tenant_id = $1 AND grant_id = $2 AND revoke_time IS NULL",
                &[&tenant_id, &grant_id, &revoked_by],
            )
            .await
            .map_err(unavailable)?;
        Ok(revoked == 1)
    }

    /// The tenant's grant resolution token, `None` when it never chose one.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_grant_resolution(
        &self,
        tenant_id: &str,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT grant_resolution FROM tenant_grant_resolution WHERE tenant_id = $1",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// Writes the tenant's grant resolution token.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_grant_resolution(
        &self,
        tenant_id: &str,
        grant_resolution: &str,
        updated_by: &str,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO tenant_grant_resolution (tenant_id, grant_resolution, updated_by) \
                 VALUES ($1, $2, $3) \
                 ON CONFLICT (tenant_id) DO UPDATE SET grant_resolution = EXCLUDED.grant_resolution, \
                   updated_by = EXCLUDED.updated_by, update_time = now()",
                &[&tenant_id, &grant_resolution, &updated_by],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}
