// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The role-template writes that carry every column, the ceilings by currency included
//! ([ADR-0303](../../../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)).
//!
//! The older `insert_role_template` and `set_role_template` call these with no ceilings by currency,
//! so a caller that predates them writes `[]` on insert and keeps the stored list on update.

use pos_ports::PortError;

use super::PostgresPeople;
use crate::store::{RowUpdate, already_exists_or_unavailable, pool_unavailable, unavailable};

/// A role template's columns as one write sets them.
#[derive(Clone, Copy, Debug)]
pub struct RoleTemplateWrite<'a> {
    /// The role name, unique within the tenant.
    pub name: &'a str,
    /// The permission ids granted directly, as JSON array text.
    pub permissions_json: &'a str,
    /// The permission ids granted only with approval, as JSON array text.
    pub permissions_with_approval_json: &'a str,
    /// The ceiling in any currency [`Self::discount_ceilings_json`] does not name, in minor units.
    pub discount_ceiling_minor: Option<i64>,
    /// The ceilings by currency, as the JSON array text of `{currency_code, amount_minor}`. `None`
    /// writes `[]` on insert and keeps the stored list on update.
    pub discount_ceilings_json: Option<&'a str>,
}

/// What a write is refused with when another role of the tenant has the name.
const NAME_IN_USE: &str = "the role name is already in use in the tenant";

impl PostgresPeople {
    /// Inserts a role template with every column `write` sets, and returns its version.
    ///
    /// # Errors
    ///
    /// [`PortError::already_exists`] if the tenant already has a role with that `name` (the
    /// `role_templates_name_key` index), and [`PortError::unavailable`] if the database cannot be
    /// reached or the insert fails otherwise (including a ceilings text that is not a JSON array).
    pub async fn insert_role(
        &self,
        id: &str,
        tenant_id: &str,
        write: &RoleTemplateWrite<'_>,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let ceilings = write.discount_ceilings_json.unwrap_or("[]");
        let row = connection
            .query_one(
                "INSERT INTO role_templates (id, tenant_id, name, permissions, \
                     permissions_with_approval, discount_ceiling_minor, discount_ceilings) \
                 VALUES ($1, $2, $3, $4::text::jsonb, $5::text::jsonb, $6, $7::text::jsonb) \
                 RETURNING xmin::text",
                &[
                    &id,
                    &tenant_id,
                    &write.name,
                    &write.permissions_json,
                    &write.permissions_with_approval_json,
                    &write.discount_ceiling_minor,
                    &ceilings,
                ],
            )
            .await
            .map_err(|error| already_exists_or_unavailable(error, NAME_IN_USE))?;
        Ok(row.get(0))
    }

    /// Updates a role template's columns and status, only if the row is still at `expected`. With no
    /// ceilings by currency in `write`, the stored list is kept.
    ///
    /// # Errors
    ///
    /// [`PortError::already_exists`] if another role of the tenant has that `name`, and
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn update_role(
        &self,
        tenant_id: &str,
        id: &str,
        write: &RoleTemplateWrite<'_>,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE role_templates \
                 SET name = $3, permissions = $4::text::jsonb, \
                     permissions_with_approval = $5::text::jsonb, status = $6, \
                     discount_ceiling_minor = $7, \
                     discount_ceilings = COALESCE($9::text::jsonb, discount_ceilings), \
                     updated_at = now() \
                 WHERE tenant_id = $1 AND id = $2 \
                 AND xmin::text = $8 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &id,
                    &write.name,
                    &write.permissions_json,
                    &write.permissions_with_approval_json,
                    &status,
                    &write.discount_ceiling_minor,
                    &expected,
                    &write.discount_ceilings_json,
                ],
            )
            .await
            .map_err(|error| already_exists_or_unavailable(error, NAME_IN_USE))?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM role_templates WHERE tenant_id = $1 AND id = $2",
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }
}
