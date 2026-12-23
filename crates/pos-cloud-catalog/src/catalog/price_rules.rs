// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A channel's prices derived from one base channel, per menu
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 1): opening a channel is one rule, not a price typed for every item. A price typed on
//! a placement for the channel is the per-item override and wins.

use serde::Serialize;

use pos_core::menu::PriceDerivation;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::TenantId;
use pos_proto::menu::PriceAdjustMode;
use pos_proto::wire_enum::Open;

use super::MenuId;

/// How one channel's prices follow a base channel's on one menu (and the menus that inherit it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct MenuPriceRule {
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The menu it applies on.
    pub menu_id: MenuId,
    /// The channel whose prices it derives.
    pub sales_channel: Open<SalesChannel>,
    /// The channel whose typed prices it starts from.
    pub base_sales_channel: Open<SalesChannel>,
    /// The adjustment: `PRICE_ADJUST_MODE_NONE`, `_PLUS_AMOUNT` or `_PLUS_PERCENT`.
    pub adjust_mode: Open<PriceAdjustMode>,
    /// Minor units, for `PLUS_AMOUNT` (may be negative).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub amount: Option<i64>,
    /// Basis points, for `PLUS_PERCENT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub bps: Option<i32>,
    /// The step a derived price rounds to, half up, in minor units; 0 for none.
    #[serde(default)]
    pub rounding_step: i64,
}

impl MenuPriceRule {
    /// The derivation `pos_core` applies.
    #[must_use]
    pub fn derivation(&self) -> PriceDerivation {
        PriceDerivation {
            mode: self.adjust_mode.known(),
            amount: self.amount,
            bps: self.bps,
            rounding_step: self.rounding_step,
        }
    }
}
