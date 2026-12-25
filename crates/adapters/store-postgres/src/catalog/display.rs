// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Display categories, each with its optional parent
//! ([ADR-0288](../../../../../docs/adr/0288-a-display-category-may-have-a-parent.md)) and its order
//! among its siblings ([ADR-0312](../../../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)).

use pos_ports::PortError;

use super::{CatalogTaxonomyRow, PostgresCatalog};
use crate::store::{RowUpdate, pool_unavailable, unavailable};

impl PostgresCatalog {
    /// Inserts a display category.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_display_category(
        &self,
        display_category_id: &str,
        tenant_id: &str,
        name: &str,
        parent_display_category_id: Option<&str>,
        sort: i32,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_display_categories \
                 (display_category_id, tenant_id, name, parent_display_category_id, sort) \
                 VALUES ($1, $2, $3, $4, $5) \
                 RETURNING xmin::text",
                &[
                    &display_category_id,
                    &tenant_id,
                    &name,
                    &parent_display_category_id,
                    &sort,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's display categories, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_display_categories(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogTaxonomyRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT display_category_id, tenant_id, name, status, xmin::text, \
                 parent_display_category_id, sort \
                 FROM catalog_display_categories \
                 WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogTaxonomyRow {
                id: row.get(0),
                tenant_id: row.get(1),
                parent_id: row.get(5),
                name: row.get(2),
                status: row.get(3),
                sort: row.get(6),
                version: row.get(4),
            })
            .collect())
    }

    /// Renames a display category and sets its parent, order and status. Applies only if the row is
    /// still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_display_category(
        &self,
        tenant_id: &str,
        display_category_id: &str,
        name: &str,
        parent_display_category_id: Option<&str>,
        sort: i32,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_display_categories SET name = $3, status = $4, \
                 parent_display_category_id = $6, sort = $7, updated_at = now() \
                 WHERE tenant_id = $1 AND display_category_id = $2 \
                 AND xmin::text = $5 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &display_category_id,
                    &name,
                    &status,
                    &expected,
                    &parent_display_category_id,
                    &sort,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_display_categories WHERE tenant_id = $1 AND display_category_id = $2",
                &[&tenant_id, &display_category_id],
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
