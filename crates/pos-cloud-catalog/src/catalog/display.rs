// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The display taxonomy's authoring records (ADR-0066 entity 11, ADR-0288).

use serde::Serialize;

use pos_proto::ids::{DisplayCategoryId, DisplaySubcategoryId, TenantId};

use crate::registry::EntityStatus;

#[cfg(doc)]
use super::ItemCategory;

/// A display category — the **presentation** taxonomy a screen groups by (ADR-0066 entity 11).
///
/// Deliberately distinct from an [`ItemCategory`] (the operational taxonomy): a screen may show a
/// "Summer specials" tab whose items report under "Pizza". Its id is a [`DisplayCategoryId`] — the
/// same id the compiled [`pos_proto::DisplayCategory`] carries, the way an item's id crosses into the
/// compiled `MenuEntry`.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[schema(as = CatalogDisplayCategory)]
pub struct DisplayCategory {
    /// The display-category id — carried into the compiled `DisplayPlan`.
    pub display_category_id: DisplayCategoryId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The name a screen shows as a tab or section.
    pub name: String,
    /// The category this one sits under, or `None` for a top-level one, a tab on the till
    /// ([ADR-0288](../../../../docs/adr/0288-a-display-category-may-have-a-parent.md)).
    #[schema(required = true)]
    pub parent_display_category_id: Option<DisplayCategoryId>,
    /// Where it sits among its siblings, ascending; `0` until somebody orders them. Siblings with
    /// the same value keep the order their buttons give them
    /// ([ADR-0312](../../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
    /// decision 1).
    pub sort: i32,
    /// Active or archived.
    pub status: EntityStatus,
}

/// A display sub-category — a second grouping level under a [`DisplayCategory`] (ADR-0066 entity 11).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[schema(as = CatalogDisplaySubcategory)]
pub struct DisplaySubcategory {
    /// The display-sub-category id — carried into the compiled plan.
    pub display_subcategory_id: DisplaySubcategoryId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The parent display category.
    pub display_category_id: DisplayCategoryId,
    /// The name a screen shows.
    pub name: String,
    /// Active or archived.
    pub status: EntityStatus,
}
