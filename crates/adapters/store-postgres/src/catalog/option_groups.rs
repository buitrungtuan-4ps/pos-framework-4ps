// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A modifier group's option and assignment rows
//! ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md),
//! migration 0116): read beside the groups, and replaced whole in the transaction that writes one.

use pos_ports::PortError;

use super::{CatalogModifierGroupRow, PostgresCatalog};
use crate::store::{pool_unavailable, unavailable};

/// One option of a modifier group ([ADR-0291](../../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogGroupOptionRow {
    /// The group it belongs to.
    pub modifier_group_id: String,
    /// The master item offered.
    pub menu_item_id: String,
    /// An `OPTION_PRICE_MODE_*` token.
    pub price_mode: String,
    /// Minor units, when the mode takes an amount.
    pub price_amount: Option<i64>,
    /// Basis points, when the mode takes a share.
    pub price_bps: Option<i32>,
    /// Chosen before anyone taps.
    pub preselected: bool,
    /// How many of it one line may take.
    pub max_quantity: i32,
    /// Its place in the group.
    pub sort: i32,
    /// What one of it weighs when a combo's price is split, minor units, or `None` (ADR-0295
    /// decision 4).
    pub allocation_price: Option<i64>,
}

/// One item a modifier group is attached to, with that item's overrides (ADR-0291).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogGroupAssignmentRow {
    /// The group.
    pub modifier_group_id: String,
    /// The item it is attached to.
    pub menu_item_id: String,
    /// The fewest choices on this item, or null for the group's own.
    pub min_select: Option<i32>,
    /// The most choices on this item, or null for the group's own.
    pub max_select: Option<i32>,
    /// The group's place among the item's groups.
    pub sort: i32,
    /// Per-option overrides, as JSON text.
    pub option_overrides_json: String,
}

/// A modifier group as written: the group row and the rows of its links (ADR-0291).
#[derive(Clone, Debug)]
pub struct CatalogModifierGroupWrite<'a> {
    /// The group's own columns; `version` is ignored.
    pub group: &'a CatalogModifierGroupRow,
    /// Its options, replacing whatever it had.
    pub options: &'a [CatalogGroupOptionRow],
    /// Its assignments, replacing whatever it had.
    pub assignments: &'a [CatalogGroupAssignmentRow],
}

impl PostgresCatalog {
    /// A tenant's modifier-group options and assignments, each in group then display order
    /// (ADR-0291).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_modifier_group_links(
        &self,
        tenant_id: &str,
    ) -> Result<(Vec<CatalogGroupOptionRow>, Vec<CatalogGroupAssignmentRow>), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let options = connection
            .query(
                "SELECT modifier_group_id, menu_item_id, price_mode, price_amount, price_bps, \
                 preselected, max_quantity, sort, allocation_price FROM catalog_modifier_group_options \
                 WHERE tenant_id = $1 ORDER BY modifier_group_id, sort, menu_item_id",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        let assignments = connection
            .query(
                "SELECT modifier_group_id, menu_item_id, min_select, max_select, sort, \
                 option_overrides::text FROM catalog_modifier_group_assignments \
                 WHERE tenant_id = $1 ORDER BY modifier_group_id, sort, menu_item_id",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok((
            options
                .iter()
                .map(|row| CatalogGroupOptionRow {
                    modifier_group_id: row.get(0),
                    menu_item_id: row.get(1),
                    price_mode: row.get(2),
                    price_amount: row.get(3),
                    price_bps: row.get(4),
                    preselected: row.get(5),
                    max_quantity: row.get(6),
                    sort: row.get(7),
                    allocation_price: row.get(8),
                })
                .collect(),
            assignments
                .iter()
                .map(|row| CatalogGroupAssignmentRow {
                    modifier_group_id: row.get(0),
                    menu_item_id: row.get(1),
                    min_select: row.get(2),
                    max_select: row.get(3),
                    sort: row.get(4),
                    option_overrides_json: row.get(5),
                })
                .collect(),
        ))
    }
}

/// Replaces a modifier group's option and assignment rows inside `transaction` (ADR-0291).
pub(super) async fn replace_group_links(
    transaction: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    modifier_group_id: &str,
    write: &CatalogModifierGroupWrite<'_>,
) -> Result<(), PortError> {
    for table in [
        "catalog_modifier_group_options",
        "catalog_modifier_group_assignments",
    ] {
        transaction
            .execute(
                &format!("DELETE FROM {table} WHERE tenant_id = $1 AND modifier_group_id = $2"),
                &[&tenant_id, &modifier_group_id],
            )
            .await
            .map_err(unavailable)?;
    }
    for option in write.options {
        transaction
            .execute(
                "INSERT INTO catalog_modifier_group_options \
                 (tenant_id, modifier_group_id, menu_item_id, price_mode, price_amount, price_bps, \
                  preselected, max_quantity, sort, allocation_price) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                &[
                    &tenant_id,
                    &modifier_group_id,
                    &option.menu_item_id,
                    &option.price_mode,
                    &option.price_amount,
                    &option.price_bps,
                    &option.preselected,
                    &option.max_quantity,
                    &option.sort,
                    &option.allocation_price,
                ],
            )
            .await
            .map_err(unavailable)?;
    }
    for assignment in write.assignments {
        transaction
            .execute(
                "INSERT INTO catalog_modifier_group_assignments \
                 (tenant_id, modifier_group_id, menu_item_id, min_select, max_select, sort, \
                  option_overrides) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7::text::jsonb)",
                &[
                    &tenant_id,
                    &modifier_group_id,
                    &assignment.menu_item_id,
                    &assignment.min_select,
                    &assignment.max_select,
                    &assignment.sort,
                    &assignment.option_overrides_json,
                ],
            )
            .await
            .map_err(unavailable)?;
    }
    Ok(())
}
