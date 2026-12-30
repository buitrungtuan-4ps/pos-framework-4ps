// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Reading one node of every tree of a tenant, for the stores' published countries
//! ([ADR-0318](../../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)).

use pos_ports::PortError;
use pos_proto::ids::TenantId;

use super::PostgresConfigTrees;
use crate::store::{pool_unavailable, unavailable};

impl PostgresConfigTrees {
    /// Each of a tenant's trees' four current layers holding `node` alone, as `(store_id, layers JSON
    /// text)`: what reading the stores' published countries needs (ADR-0318 decision 3). The other nodes
    /// stay in the database, a menu among them: a thousand stores' menus are most of a gigabyte.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_layers(
        &self,
        tenant: TenantId,
        node: &str,
    ) -> Result<Vec<(String, String)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT store_id, (SELECT jsonb_agg(CASE WHEN layer ? $2::text \
                 THEN jsonb_build_object($2::text, layer -> $2::text) ELSE '{}'::jsonb END ORDER BY place) \
                 FROM jsonb_array_elements(state -> 'layers') WITH ORDINALITY AS l (layer, place))::text \
                 FROM config_trees WHERE tenant_id = $1",
                &[&tenant.to_string(), &node],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }
}
