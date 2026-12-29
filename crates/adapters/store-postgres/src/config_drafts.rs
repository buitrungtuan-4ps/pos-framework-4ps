// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store's saved, unpublished node bodies over PostgreSQL
//! ([ADR-0331](../../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).
//!
//! One row per `(tenant, store, node)`; `doc` is the whole draft as `jsonb` (`config_node_drafts`,
//! migration 0132). This adapter keeps only the SQL and hands back the raw JSON text;
//! `pos-cloud-config` implements its `ConfigDrafts` seam over this type and does the
//! (de)serialisation, the split `settings` uses. Tenant scoping is an explicit
//! `WHERE tenant_id = $1`; the migration's RLS policy is the second line.

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// The draft store over a shared pool. Built by
/// [`PostgresStore::config_drafts`](crate::PostgresStore::config_drafts).
#[derive(Clone, Debug)]
pub struct PostgresConfigDrafts {
    pool: Pool,
}

impl PostgresConfigDrafts {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// A store's drafts, as JSON text, in node order.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch(&self, tenant_id: &str, store_id: &str) -> Result<Vec<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT doc::text FROM config_node_drafts \
                 WHERE tenant_id = $1 AND store_id = $2 ORDER BY node",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| row.get(0)).collect())
    }

    /// Saves a draft, replacing the one for the same node at the same store.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn upsert(
        &self,
        tenant_id: &str,
        store_id: &str,
        node: &str,
        doc_json: &str,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO config_node_drafts (tenant_id, store_id, node, doc) \
                 VALUES ($1, $2, $3, $4::text::jsonb) \
                 ON CONFLICT (tenant_id, store_id, node) \
                 DO UPDATE SET doc = EXCLUDED.doc, update_time = now()",
                &[&tenant_id, &store_id, &node, &doc_json],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Removes one node's draft, and says whether there was one.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete(
        &self,
        tenant_id: &str,
        store_id: &str,
        node: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let removed = connection
            .execute(
                "DELETE FROM config_node_drafts \
                 WHERE tenant_id = $1 AND store_id = $2 AND node = $3",
                &[&tenant_id, &store_id, &node],
            )
            .await
            .map_err(unavailable)?;
        Ok(removed > 0)
    }

    /// Removes one node's draft while it is still `doc_json`, and says whether it did. A draft saved over it
    /// since stays.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete_saved(
        &self,
        tenant_id: &str,
        store_id: &str,
        node: &str,
        doc_json: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let removed = connection
            .execute(
                "DELETE FROM config_node_drafts \
                 WHERE tenant_id = $1 AND store_id = $2 AND node = $3 AND doc = $4::text::jsonb",
                &[&tenant_id, &store_id, &node, &doc_json],
            )
            .await
            .map_err(unavailable)?;
        Ok(removed > 0)
    }

    /// Removes every draft of a store, and says how many there were.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete_store(&self, tenant_id: &str, store_id: &str) -> Result<u64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "DELETE FROM config_node_drafts WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(unavailable)
    }
}
