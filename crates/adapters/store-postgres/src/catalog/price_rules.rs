// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A menu's channel price rules
//! ([ADR-0292](../../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md),
//! migration 0117), keyed by (menu, channel, price list)
//! ([ADR-0300](../../../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md),
//! migration 0121).

use pos_ports::PortError;

use super::PostgresCatalog;
use crate::store::{pool_unavailable, unavailable};

/// One channel's price rule on one menu, as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogPriceRuleRow {
    /// The owning tenant.
    pub tenant_id: String,
    /// The menu.
    pub menu_id: String,
    /// The derived channel, a `SALES_CHANNEL_*` token.
    pub sales_channel: String,
    /// The price list it prices under the channel; `""` for the channel's own rule.
    pub price_list_code: String,
    /// The base channel, a `SALES_CHANNEL_*` token.
    pub base_sales_channel: String,
    /// A `PRICE_ADJUST_MODE_*` token.
    pub adjust_mode: String,
    /// Minor units, for `PLUS_AMOUNT`.
    pub amount: Option<i64>,
    /// Basis points, for `PLUS_PERCENT`.
    pub bps: Option<i32>,
    /// Minor units the price rounds to; 0 for none.
    pub rounding_step: i64,
}

impl PostgresCatalog {
    /// A tenant's channel price rules, by menu then channel.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_price_rules(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogPriceRuleRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, menu_id, sales_channel, base_sales_channel, adjust_mode, amount, \
                 bps, rounding_step, price_list_code FROM catalog_menu_price_rules \
                 WHERE tenant_id = $1 ORDER BY menu_id, sales_channel, price_list_code",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogPriceRuleRow {
                tenant_id: row.get(0),
                menu_id: row.get(1),
                sales_channel: row.get(2),
                base_sales_channel: row.get(3),
                adjust_mode: row.get(4),
                amount: row.get(5),
                bps: row.get(6),
                rounding_step: row.get(7),
                price_list_code: row.get(8),
            })
            .collect())
    }

    /// Sets the rule for its (menu, channel, price list), replacing any it had.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or a check refuses the row.
    pub async fn upsert_price_rule(&self, rule: &CatalogPriceRuleRow) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO catalog_menu_price_rules (tenant_id, menu_id, sales_channel, \
                 base_sales_channel, adjust_mode, amount, bps, rounding_step, price_list_code) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
                 ON CONFLICT (menu_id, sales_channel, price_list_code) DO UPDATE SET \
                 base_sales_channel = EXCLUDED.base_sales_channel, \
                 adjust_mode = EXCLUDED.adjust_mode, amount = EXCLUDED.amount, \
                 bps = EXCLUDED.bps, rounding_step = EXCLUDED.rounding_step \
                 WHERE catalog_menu_price_rules.tenant_id = EXCLUDED.tenant_id",
                &[
                    &rule.tenant_id,
                    &rule.menu_id,
                    &rule.sales_channel,
                    &rule.base_sales_channel,
                    &rule.adjust_mode,
                    &rule.amount,
                    &rule.bps,
                    &rule.rounding_step,
                    &rule.price_list_code,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// Removes the rule for (menu, channel, price list); whether there was one. `price_list_code`
    /// is `""` for the channel's own rule.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn remove_price_rule(
        &self,
        tenant_id: &str,
        menu_id: &str,
        sales_channel: &str,
        price_list_code: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let removed = connection
            .execute(
                "DELETE FROM catalog_menu_price_rules \
                 WHERE tenant_id = $1 AND menu_id = $2 AND sales_channel = $3 \
                 AND price_list_code = $4",
                &[&tenant_id, &menu_id, &sales_channel, &price_list_code],
            )
            .await
            .map_err(unavailable)?;
        Ok(removed > 0)
    }
}
