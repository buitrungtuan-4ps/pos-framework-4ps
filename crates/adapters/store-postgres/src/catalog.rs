// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud catalog authoring model over PostgreSQL (Phase 2a, [ADR-0066](../../../../docs/adr/0066-cloud-catalog.md)).
//!
//! Items, menus (with an inheritance edge) and menu placements (an item in a menu with its per-channel
//! prices). This adapter keeps only the SQL and returns plain rows; `pos-cloud` implements its
//! `CatalogStore` seam over this type and compiles the model into a `MenuBook`. Tenant scoping is an
//! explicit `WHERE tenant_id = $1` filter (the cloud connects as the trusted pool owner, which bypasses
//! RLS; the migration's policy is the belt-and-suspenders second line), exactly as the registry does.
//! Its methods use distinct verbs from the seam (`insert`/`fetch`/`set`/`upsert`/`delete`) so the seam
//! impl calls the SQL and never itself.
//!
//! `prices` is a `jsonb` column read and written as one opaque document via the `text::jsonb` cast the
//! config-tree adapter uses; the `pos-cloud` seam serialises the price list into it and back.

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{RowUpdate, pool_unavailable, unavailable, window_total};

mod option_groups;
mod price_rules;
use option_groups::replace_group_links;
pub use option_groups::{
    CatalogGroupAssignmentRow, CatalogGroupOptionRow, CatalogModifierGroupWrite,
};
pub use price_rules::CatalogPriceRuleRow;

mod display;

/// An item as listed — the product master.
#[derive(Clone, Debug)]
pub struct CatalogItemRow {
    /// The item id (a ULID string), shared with the compiled menu entry.
    pub menu_item_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The human name.
    pub name: String,
    /// The per-locale names as a JSON object (locale code → name), the `name_translations` jsonb
    /// column verbatim; `{}` when the item has none (ADR-0074).
    pub name_translations: String,
    /// The tax class id (a ULID string).
    pub tax_class_id: String,
    /// The operational category id (a ULID string), or `None` if unclassified.
    pub item_category_id: Option<String>,
    /// The operational sub-category id (a ULID string), or `None`.
    pub item_subcategory_id: Option<String>,
    /// The course this item goes out on (a ULID string), or `None` for an item on no course
    /// ([ADR-0130](../../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
    pub course_id: Option<String>,
    /// The item's image (a media id ULID string), or `None` (ADR-0075).
    pub image_ref: Option<String>,
    /// `active` or `archived`.
    pub status: String,
    /// The item's barcodes, PLU and open price as a JSON object, the `codes` jsonb column verbatim;
    /// `{}` when it has none ([ADR-0222](../../../../docs/adr/0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)).
    pub codes: String,
    /// An `ITEM_KIND_*` token; `ITEM_KIND_UNSPECIFIED` for a standard item (ADR-0291 decision 6).
    pub kind: String,
    /// A combo's own `COMBO_TAX_MODE_*`, or `None` (ADR-0295 decision 3).
    pub combo_tax_mode: Option<String>,
    /// A combo's own `COMBO_COMPONENT_VOID_*`, or `None` (ADR-0295 decision 9).
    pub combo_component_void: Option<String>,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// An item category or sub-category as listed. A sub-category carries its parent category id; a
/// top-level category leaves `parent_id` `None`. One row type serves both tables.
#[derive(Clone, Debug)]
pub struct CatalogTaxonomyRow {
    /// The category or sub-category id (a ULID string).
    pub id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The parent category id for a sub-category, else `None`.
    pub parent_id: Option<String>,
    /// The human name.
    pub name: String,
    /// `active` or `archived`.
    pub status: String,
    /// Where a display category sits among its siblings (ADR-0312); `0` for every other row.
    pub sort: i32,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// A tax class as listed — a named bucket an item belongs to.
#[derive(Clone, Debug)]
pub struct CatalogTaxClassRow {
    /// The tax-class id (a ULID string), the id an item's `tax_class_id` references.
    pub tax_class_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The human name.
    pub name: String,
    /// `active` or `archived`.
    pub status: String,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// A layout button as listed — one item's button in a per-channel layout.
#[derive(Clone, Debug)]
pub struct CatalogLayoutButtonRow {
    /// The owning tenant.
    pub tenant_id: String,
    /// The channel wire token this button lays out.
    pub sales_channel: String,
    /// The display category (a ULID string) the button sits under.
    pub display_category_id: String,
    /// The display sub-category (a ULID string), or `None` for a button directly under the category.
    pub display_subcategory_id: Option<String>,
    /// The item the button orders (a ULID string).
    pub menu_item_id: String,
    /// The caption to show.
    pub label: String,
    /// The grid column, or `None` for a flowing layout.
    pub grid_column: Option<i32>,
    /// The grid row, or `None` for a flowing layout.
    pub grid_row: Option<i32>,
    /// The display order within its group.
    pub sort: i32,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// A modifier group as listed — a selection rule plus its members and attachments as JSON arrays.
#[derive(Clone, Debug)]
pub struct CatalogModifierGroupRow {
    /// The modifier-group id (a ULID string).
    pub modifier_group_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The human name.
    pub name: String,
    /// The minimum number of choices.
    pub min_select: i32,
    /// The maximum number of choices.
    pub max_select: i32,
    /// The member item ids (the modifiers offered), as the JSON text stored in the `jsonb` column.
    pub member_item_ids_json: String,
    /// The attached item ids (the items this group modifies), as JSON text.
    pub attached_item_ids_json: String,
    /// `active` or `archived`.
    pub status: String,
    /// The group's pricing mode, a `GROUP_PRICING_MODE_*` token (ADR-0291).
    pub pricing_mode: String,
    /// Each choice is 1/N of one item.
    pub split: bool,
    /// Printed for the kitchen only.
    pub kitchen_only: bool,
    /// The per-locale names, as the JSON text stored in the `jsonb` column.
    pub name_translations_json: String,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// A menu as listed — a named set that may inherit from a parent.
#[derive(Clone, Debug)]
pub struct CatalogMenuRow {
    /// The menu id (a ULID string).
    pub menu_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The human name.
    pub name: String,
    /// The parent menu id, or `None` for a root menu.
    pub parent_menu_id: Option<String>,
    /// `active` or `archived`.
    pub status: String,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// A menu section as listed — an authoring grouping within a menu.
#[derive(Clone, Debug)]
pub struct CatalogMenuSectionRow {
    /// The section id (a ULID string).
    pub menu_section_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The menu this section belongs to.
    pub menu_id: String,
    /// The human name.
    pub name: String,
    /// Where the section sorts within its menu, ascending.
    pub sort: i32,
    /// `active` or `archived`.
    pub status: String,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// A placement as listed — an item in a menu, with its per-channel prices as a JSON document.
#[derive(Clone, Debug)]
pub struct CatalogPlacementRow {
    /// The owning tenant.
    pub tenant_id: String,
    /// The menu this placement belongs to.
    pub menu_id: String,
    /// The item placed.
    pub menu_item_id: String,
    /// The section this placement sits under, or `None` for an unsectioned placement.
    pub menu_section_id: Option<String>,
    /// The per-channel prices, as the JSON text stored in the `jsonb` column.
    pub prices_json: String,
    /// Whether the item is for sale in this menu right now (the published-availability floor).
    pub available: bool,
    /// The weekly windows the item is sold in, as the JSON text stored in the `jsonb` column
    /// (ADR-0292 decision 3); `[]` for always.
    pub availability_json: String,
    /// The prices typed for price lists, as the stored JSON text (ADR-0302); `[]` for none.
    pub list_prices_json: String,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// The catalog authoring store over a shared pool. Built by
/// [`PostgresStore::catalog`](crate::PostgresStore::catalog).
#[derive(Clone, Debug)]
pub struct PostgresCatalog {
    pool: Pool,
}

/// A course as listed — identity, name, its place in the service sequence, and status
/// ([ADR-0130](../../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
#[derive(Clone, Debug)]
pub struct CatalogCourseRow {
    /// The course id (a ULID string).
    pub course_id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The human name (`Starter`, `Main`, `Dessert`).
    pub name: String,
    /// Where it falls in the service sequence, ascending.
    pub sort: i32,
    /// `active` or `archived`.
    pub status: String,
    /// The version the row was read at, for a conditional write (ADR-0094). Opaque.
    pub version: String,
}

/// A combo's `catalog_items` columns: `kind`, `combo_tax_mode` and `combo_component_void`
/// ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
pub type ComboColumns<'a> = (&'a str, Option<&'a str>, Option<&'a str>);

/// The columns both item reads return, in a stable order matching [`catalog_item_row`].
const CATALOG_ITEM_COLUMNS: &str = "menu_item_id, tenant_id, name, name_translations::text, \
     tax_class_id, item_category_id, item_subcategory_id, course_id, image_ref, status, \
     xmin::text, codes::text, kind, combo_tax_mode, combo_component_void";

/// A field the item master can be ordered by, as store-postgres knows it.
///
/// Its own enum rather than a string from the caller: the `ORDER BY` fragments are the one place a
/// SQL injection could live, so they are `&'static str` literals selected by an exhaustive match and
/// nothing else. `pos-cloud`'s `ItemSort` maps onto this in one place, and
/// `clippy::wildcard_enum_match_arm` is denied workspace-wide, so adding a variant here breaks that
/// mapping at compile time instead of silently defaulting.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ItemOrder {
    /// By `created_at` — newest first when not reversed.
    #[default]
    Newest,
    /// By `name`, alphabetically when not reversed.
    Name,
    /// By `status`.
    Status,
}

/// The `ORDER BY` for one order and direction — always total, and always a literal.
///
/// The tiebreaker flips with the direction, so a reversed page really is the reverse of the forward
/// one rather than a different total order that happens to share a first column.
const fn catalog_item_order(order: ItemOrder, descending: bool) -> &'static str {
    match (order, descending) {
        (ItemOrder::Newest, false) => "ORDER BY created_at DESC, menu_item_id DESC",
        (ItemOrder::Newest, true) => "ORDER BY created_at ASC, menu_item_id ASC",
        (ItemOrder::Name, false) => "ORDER BY name ASC, menu_item_id ASC",
        (ItemOrder::Name, true) => "ORDER BY name DESC, menu_item_id DESC",
        (ItemOrder::Status, false) => "ORDER BY status ASC, menu_item_id ASC",
        (ItemOrder::Status, true) => "ORDER BY status DESC, menu_item_id DESC",
    }
}

/// The order the whole-set read imposes, and the paged read's default.
///
/// Derived from [`catalog_item_order`] rather than written twice: a page must be a window onto the
/// *same* sequence the whole-set read returns, and an `ORDER BY` that drifted on one of them would
/// make "page 2" mean nothing.
const CATALOG_ITEM_ORDER: &str = catalog_item_order(ItemOrder::Newest, false);

/// The search predicate the paged item read applies, as `$2`.
///
/// `position(lower(needle) in lower(haystack)) > 0` rather than `ILIKE '%' || needle || '%'`: a
/// substring search is what the console's box means, and `ILIKE` would read `%` and `_` in what the
/// operator typed as wildcards. Searching for "50%" should look for "50%", not for anything starting
/// "50". No escaping rule, and nothing interpolated either way — the needle is a bound parameter.
///
/// The per-locale names are searched alongside the primary one (ADR-0074): an operator typing
/// Vietnamese is the case those translations exist for, and matching only `name` would miss it.
const CATALOG_ITEM_SEARCH: &str = "($2::text IS NULL \
       OR position(lower($2) in lower(name)) > 0 \
       OR EXISTS (SELECT 1 FROM jsonb_each_text(name_translations) AS translated \
                  WHERE position(lower($2) in lower(translated.value)) > 0))";

impl PostgresCatalog {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    // --- items (tenant-scoped) ---

    /// Inserts an item.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "one INSERT binding the item's flat columns by name; the names (ADR-0074) and image \
                  (ADR-0075) columns take it over the limit, and a params struct for a single call \
                  site would obscure more than it clarifies"
    )]
    pub async fn insert_item(
        &self,
        menu_item_id: &str,
        tenant_id: &str,
        name: &str,
        name_translations: &str,
        tax_class_id: &str,
        (item_category_id, item_subcategory_id): (Option<&str>, Option<&str>),
        course_id: Option<&str>,
        image_ref: Option<&str>,
        (codes, combo): (&str, ComboColumns<'_>),
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_items \
                 (menu_item_id, tenant_id, name, name_translations, tax_class_id, item_category_id, \
                 item_subcategory_id, course_id, image_ref, codes, kind, combo_tax_mode, \
                 combo_component_void) \
                 VALUES ($1, $2, $3, $4::text::jsonb, $5, $6, $7, $8, $9, $10::text::jsonb, $11, \
                 $12, $13) \
                 RETURNING xmin::text",
                &[
                    &menu_item_id,
                    &tenant_id,
                    &name,
                    &name_translations,
                    &tax_class_id,
                    &item_category_id,
                    &item_subcategory_id,
                    &course_id,
                    &image_ref,
                    &codes,
                    &combo.0,
                    &combo.1,
                    &combo.2,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's items, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_items(&self, tenant_id: &str) -> Result<Vec<CatalogItemRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {CATALOG_ITEM_COLUMNS} FROM catalog_items \
                     WHERE tenant_id = $1 {CATALOG_ITEM_ORDER}"
                ),
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(catalog_item_row).collect())
    }

    /// One page of the tenant's items matching `search`, in the order `order`/`descending` ask for,
    /// with how many matched.
    ///
    /// `count(*) OVER()` rides on the windowed `SELECT`: one round trip, one snapshot, so the count
    /// cannot disagree with the page it labels — and it counts what the *search* matched, not the
    /// tenant's whole master. An empty window carries no count at all, which [`window_total`]
    /// answers with a second query rather than a misleading zero.
    ///
    /// Every `ORDER BY` this can produce is total and is a literal — see [`catalog_item_order`] and
    /// [`CATALOG_ITEM_SEARCH`]. The default order is covered by `catalog_items_by_tenant_newest`
    /// (migration 0043) and the name order by `catalog_items_by_tenant_name` (0044), so both walk an
    /// index rather than sorting the master. `status` has no index of its own: it is a two-value
    /// column, so an index would not narrow anything a scan of one tenant's items does not.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_items_page(
        &self,
        tenant_id: &str,
        search: Option<&str>,
        order: ItemOrder,
        descending: bool,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<CatalogItemRow>, i64), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let order_by = catalog_item_order(order, descending);
        let rows = connection
            .query(
                &format!(
                    "SELECT {CATALOG_ITEM_COLUMNS}, count(*) OVER() FROM catalog_items \
                     WHERE tenant_id = $1 AND {CATALOG_ITEM_SEARCH} \
                     {order_by} LIMIT $3 OFFSET $4"
                ),
                &[&tenant_id, &search, &limit, &offset],
            )
            .await
            .map_err(unavailable)?;
        // The fallback repeats the page's predicate from the same constant, so a search that
        // narrows the page narrows the count with it.
        let total = window_total(
            &connection,
            &rows,
            &format!(
                "SELECT count(*) FROM catalog_items WHERE tenant_id = $1 AND {CATALOG_ITEM_SEARCH}"
            ),
            &[&tenant_id, &search],
        )
        .await?;
        Ok((rows.iter().map(catalog_item_row).collect(), total))
    }

    /// Renames an item, sets its tax class and status, within its tenant. Applies only if the row is
    /// still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    #[expect(
        clippy::too_many_arguments,
        reason = "one UPDATE binding the item's flat columns by name; the per-locale names column \
                  (ADR-0074) takes it one over the limit, and a params struct for a single call site \
                  would obscure more than it clarifies"
    )]
    pub async fn set_item(
        &self,
        tenant_id: &str,
        menu_item_id: &str,
        name: &str,
        name_translations: &str,
        tax_class_id: &str,
        (item_category_id, item_subcategory_id): (Option<&str>, Option<&str>),
        course_id: Option<&str>,
        image_ref: Option<&str>,
        status: &str,
        (codes, combo): (&str, ComboColumns<'_>),
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_items SET name = $3, name_translations = $4::text::jsonb, \
                 tax_class_id = $5, item_category_id = $6, item_subcategory_id = $7, \
                 course_id = $8, image_ref = $9, status = $10, codes = $12::text::jsonb, \
                 kind = $13, combo_tax_mode = $14, combo_component_void = $15, updated_at = now() \
                 WHERE tenant_id = $1 AND menu_item_id = $2 \
                 AND xmin::text = $11 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &menu_item_id,
                    &name,
                    &name_translations,
                    &tax_class_id,
                    &item_category_id,
                    &item_subcategory_id,
                    &course_id,
                    &image_ref,
                    &status,
                    &expected,
                    &codes,
                    &combo.0,
                    &combo.1,
                    &combo.2,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_items WHERE tenant_id = $1 AND menu_item_id = $2",
                &[&tenant_id, &menu_item_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- tax classes (tenant-scoped) ---

    /// Inserts a tax class.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_tax_class(
        &self,
        tax_class_id: &str,
        tenant_id: &str,
        name: &str,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_tax_classes (tax_class_id, tenant_id, name) \
                 VALUES ($1, $2, $3) \
                 RETURNING xmin::text",
                &[&tax_class_id, &tenant_id, &name],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's tax classes, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_tax_classes(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogTaxClassRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tax_class_id, tenant_id, name, status, xmin::text FROM catalog_tax_classes \
                 WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogTaxClassRow {
                tax_class_id: row.get(0),
                tenant_id: row.get(1),
                name: row.get(2),
                status: row.get(3),
                version: row.get(4),
            })
            .collect())
    }

    /// Renames a tax class and sets its status, within its tenant. Applies only if the row is still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_tax_class(
        &self,
        tenant_id: &str,
        tax_class_id: &str,
        name: &str,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_tax_classes SET name = $3, status = $4, updated_at = now() \
                 WHERE tenant_id = $1 AND tax_class_id = $2 \
                 AND xmin::text = $5 RETURNING xmin::text",
                &[&tenant_id, &tax_class_id, &name, &status, &expected],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_tax_classes WHERE tenant_id = $1 AND tax_class_id = $2",
                &[&tenant_id, &tax_class_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- item taxonomy: categories and sub-categories (tenant-scoped) ---

    /// Inserts an item category.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_item_category(
        &self,
        item_category_id: &str,
        tenant_id: &str,
        name: &str,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_item_categories (item_category_id, tenant_id, name) \
                 VALUES ($1, $2, $3) \
                 RETURNING xmin::text",
                &[&item_category_id, &tenant_id, &name],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's item categories, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_item_categories(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogTaxonomyRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT item_category_id, tenant_id, name, status, xmin::text \
                 FROM catalog_item_categories \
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
                parent_id: None,
                name: row.get(2),
                status: row.get(3),
                sort: 0,
                version: row.get(4),
            })
            .collect())
    }

    /// Renames an item category and sets its status, within its tenant. Applies only if the row is still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_item_category(
        &self,
        tenant_id: &str,
        item_category_id: &str,
        name: &str,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_item_categories SET name = $3, status = $4, updated_at = now() \
                 WHERE tenant_id = $1 AND item_category_id = $2 \
                 AND xmin::text = $5 RETURNING xmin::text",
                &[&tenant_id, &item_category_id, &name, &status, &expected],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_item_categories WHERE tenant_id = $1 AND item_category_id = $2",
                &[&tenant_id, &item_category_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    /// Inserts an item sub-category under a parent category.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_item_subcategory(
        &self,
        item_subcategory_id: &str,
        tenant_id: &str,
        item_category_id: &str,
        name: &str,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_item_subcategories \
                 (item_subcategory_id, tenant_id, item_category_id, name) VALUES ($1, $2, $3, $4) \
                 RETURNING xmin::text",
                &[&item_subcategory_id, &tenant_id, &item_category_id, &name],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's item sub-categories, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_item_subcategories(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogTaxonomyRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT item_subcategory_id, tenant_id, item_category_id, name, status, xmin::text \
                 FROM catalog_item_subcategories WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogTaxonomyRow {
                id: row.get(0),
                tenant_id: row.get(1),
                parent_id: Some(row.get(2)),
                name: row.get(3),
                status: row.get(4),
                sort: 0,
                version: row.get(5),
            })
            .collect())
    }

    /// Renames an item sub-category, (re)parents it and sets its status. Applies only if the row is still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_item_subcategory(
        &self,
        tenant_id: &str,
        item_subcategory_id: &str,
        item_category_id: &str,
        name: &str,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_item_subcategories SET item_category_id = $3, name = $4, \
                 status = $5, updated_at = now() \
                 WHERE tenant_id = $1 AND item_subcategory_id = $2 \
                 AND xmin::text = $6 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &item_subcategory_id,
                    &item_category_id,
                    &name,
                    &status,
                    &expected,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_item_subcategories WHERE tenant_id = $1 AND item_subcategory_id = $2",
                &[&tenant_id, &item_subcategory_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- display taxonomy: categories and sub-categories (tenant-scoped) ---

    /// Inserts a display sub-category under a parent display category.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_display_subcategory(
        &self,
        display_subcategory_id: &str,
        tenant_id: &str,
        display_category_id: &str,
        name: &str,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_display_subcategories \
                 (display_subcategory_id, tenant_id, display_category_id, name) \
                 VALUES ($1, $2, $3, $4) \
                 RETURNING xmin::text",
                &[
                    &display_subcategory_id,
                    &tenant_id,
                    &display_category_id,
                    &name,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's display sub-categories, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_display_subcategories(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogTaxonomyRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT display_subcategory_id, tenant_id, display_category_id, name, status, xmin::text \
                 FROM catalog_display_subcategories WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogTaxonomyRow {
                id: row.get(0),
                tenant_id: row.get(1),
                parent_id: Some(row.get(2)),
                name: row.get(3),
                status: row.get(4),
                sort: 0,
                version: row.get(5),
            })
            .collect())
    }

    /// Renames a display sub-category, (re)parents it and sets its status. Applies only if the row is
    /// still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_display_subcategory(
        &self,
        tenant_id: &str,
        display_subcategory_id: &str,
        display_category_id: &str,
        name: &str,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_display_subcategories SET display_category_id = $3, name = $4, \
                 status = $5, updated_at = now() \
                 WHERE tenant_id = $1 AND display_subcategory_id = $2 \
                 AND xmin::text = $6 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &display_subcategory_id,
                    &display_category_id,
                    &name,
                    &status,
                    &expected,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_display_subcategories WHERE tenant_id = $1 AND display_subcategory_id = $2",
                &[&tenant_id, &display_subcategory_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- layout buttons (tenant-scoped, keyed by (tenant, sales_channel, menu_item_id)) ---

    /// Inserts or replaces a layout button by its `(sales_channel, menu_item_id)` pair within a tenant.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    /// Inserts a layout button, refusing if one already holds its
    /// `(tenant, sales_channel, menu_item_id)` identity.
    ///
    /// `ON CONFLICT DO NOTHING ... RETURNING` makes the refusal one round trip: no row back means
    /// the key was taken. Before this the statement was an upsert, so placing a button on a channel
    /// where that item already had one silently replaced its label, grid position and sort order.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "a layout button is a flat row of presentation columns (channel, category, \
                  optional sub-category, item, label, optional grid column/row, sort); a params \
                  struct would only move the list up one level"
    )]
    pub async fn insert_layout_button(
        &self,
        tenant_id: &str,
        sales_channel: &str,
        display_category_id: &str,
        display_subcategory_id: Option<&str>,
        menu_item_id: &str,
        label: &str,
        grid_column: Option<i32>,
        grid_row: Option<i32>,
        sort: i32,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let inserted = connection
            .query_opt(
                "INSERT INTO catalog_layout_buttons \
                 (tenant_id, sales_channel, display_category_id, display_subcategory_id, \
                  menu_item_id, label, grid_column, grid_row, sort) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
                 ON CONFLICT (tenant_id, sales_channel, menu_item_id) DO NOTHING \
                 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &sales_channel,
                    &display_category_id,
                    &display_subcategory_id,
                    &menu_item_id,
                    &label,
                    &grid_column,
                    &grid_row,
                    &sort,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(inserted.map(|row| row.get(0)))
    }

    /// Replaces a layout button's presentation columns, only at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "the same flat row as `insert_layout_button`, plus the version to compare"
    )]
    pub async fn update_layout_button_at(
        &self,
        tenant_id: &str,
        sales_channel: &str,
        display_category_id: &str,
        display_subcategory_id: Option<&str>,
        menu_item_id: &str,
        label: &str,
        grid_column: Option<i32>,
        grid_row: Option<i32>,
        sort: i32,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_layout_buttons SET \
                  display_category_id = $3, display_subcategory_id = $4, label = $6, \
                  grid_column = $7, grid_row = $8, sort = $9, updated_at = now() \
                 WHERE tenant_id = $1 AND sales_channel = $2 AND menu_item_id = $5 \
                 AND xmin::text = $10 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &sales_channel,
                    &display_category_id,
                    &display_subcategory_id,
                    &menu_item_id,
                    &label,
                    &grid_column,
                    &grid_row,
                    &sort,
                    &expected,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_layout_buttons \
                 WHERE tenant_id = $1 AND sales_channel = $2 AND menu_item_id = $3",
                &[&tenant_id, &sales_channel, &menu_item_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    /// Lists a tenant's layout buttons across all channels, by channel then display order.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_layout_buttons(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogLayoutButtonRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, sales_channel, display_category_id, display_subcategory_id, \
                 menu_item_id, label, grid_column, grid_row, sort, xmin::text \
                 FROM catalog_layout_buttons WHERE tenant_id = $1 \
                 ORDER BY sales_channel, sort",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogLayoutButtonRow {
                tenant_id: row.get(0),
                sales_channel: row.get(1),
                display_category_id: row.get(2),
                display_subcategory_id: row.get(3),
                menu_item_id: row.get(4),
                label: row.get(5),
                grid_column: row.get(6),
                grid_row: row.get(7),
                sort: row.get(8),
                version: row.get(9),
            })
            .collect())
    }

    /// Removes a layout button by its `(sales_channel, menu_item_id)` pair within a tenant. Returns
    /// whether a row was found and removed.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete_layout_button(
        &self,
        tenant_id: &str,
        sales_channel: &str,
        menu_item_id: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let changed = connection
            .execute(
                "DELETE FROM catalog_layout_buttons \
                 WHERE tenant_id = $1 AND sales_channel = $2 AND menu_item_id = $3",
                &[&tenant_id, &sales_channel, &menu_item_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(changed == 1)
    }

    // --- modifier groups (tenant-scoped) ---

    /// Inserts a modifier group with its options and assignments, in one transaction.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_modifier_group(
        &self,
        write: CatalogModifierGroupWrite<'_>,
    ) -> Result<String, PortError> {
        let group = write.group;
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let row = transaction
            .query_one(
                "INSERT INTO catalog_modifier_groups \
                 (modifier_group_id, tenant_id, name, min_select, max_select, member_item_ids, \
                  attached_item_ids, pricing_mode, split, kitchen_only, name_translations) \
                 VALUES ($1, $2, $3, $4, $5, $6::text::jsonb, $7::text::jsonb, $8, $9, $10, \
                         $11::text::jsonb) \
                 RETURNING xmin::text",
                &[
                    &group.modifier_group_id,
                    &group.tenant_id,
                    &group.name,
                    &group.min_select,
                    &group.max_select,
                    &group.member_item_ids_json,
                    &group.attached_item_ids_json,
                    &group.pricing_mode,
                    &group.split,
                    &group.kitchen_only,
                    &group.name_translations_json,
                ],
            )
            .await
            .map_err(unavailable)?;
        replace_group_links(
            &transaction,
            &group.tenant_id,
            &group.modifier_group_id,
            &write,
        )
        .await?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Inserts a course ([ADR-0130](../../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn insert_course(
        &self,
        course_id: &str,
        tenant_id: &str,
        name: &str,
        sort: i32,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_courses (course_id, tenant_id, name, sort) \
                 VALUES ($1, $2, $3, $4) \
                 RETURNING xmin::text",
                &[&course_id, &tenant_id, &name, &sort],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's courses **in service order**, ties broken by id.
    ///
    /// Ordered here rather than by the caller because the order is the entity's meaning: a course
    /// list is a sequence, and handing one back in insertion order would make every reader sort it
    /// again or, worse, not.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_courses(&self, tenant_id: &str) -> Result<Vec<CatalogCourseRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT course_id, tenant_id, name, sort, status, xmin::text \
                 FROM catalog_courses WHERE tenant_id = $1 ORDER BY sort ASC, course_id ASC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogCourseRow {
                course_id: row.get(0),
                tenant_id: row.get(1),
                name: row.get(2),
                sort: row.get(3),
                status: row.get(4),
                version: row.get(5),
            })
            .collect())
    }

    /// Renames a course, sets its position and/or its status. Applies only at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_course(
        &self,
        tenant_id: &str,
        course_id: &str,
        name: &str,
        sort: i32,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_courses \
                 SET name = $3, sort = $4, status = $5, updated_at = now() \
                 WHERE tenant_id = $1 AND course_id = $2 \
                 AND xmin::text = $6 RETURNING xmin::text",
                &[&tenant_id, &course_id, &name, &sort, &status, &expected],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_courses WHERE tenant_id = $1 AND course_id = $2",
                &[&tenant_id, &course_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    /// Lists a tenant's modifier groups, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_modifier_groups(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<CatalogModifierGroupRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT modifier_group_id, tenant_id, name, min_select, max_select, \
                 member_item_ids::text, attached_item_ids::text, status, xmin::text, \
                 pricing_mode, split, kitchen_only, name_translations::text \
                 FROM catalog_modifier_groups WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogModifierGroupRow {
                modifier_group_id: row.get(0),
                tenant_id: row.get(1),
                name: row.get(2),
                min_select: row.get(3),
                max_select: row.get(4),
                member_item_ids_json: row.get(5),
                attached_item_ids_json: row.get(6),
                status: row.get(7),
                version: row.get(8),
                pricing_mode: row.get(9),
                split: row.get(10),
                kitchen_only: row.get(11),
                name_translations_json: row.get(12),
            })
            .collect())
    }

    /// Sets every authored column of a modifier group and replaces its options and assignments,
    /// in one transaction. Applies only at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_modifier_group(
        &self,
        write: CatalogModifierGroupWrite<'_>,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let group = write.group;
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let updated = transaction
            .query_opt(
                "UPDATE catalog_modifier_groups SET name = $3, min_select = $4, max_select = $5, \
                 member_item_ids = $6::text::jsonb, attached_item_ids = $7::text::jsonb, \
                 status = $8, pricing_mode = $9, split = $10, kitchen_only = $11, \
                 name_translations = $12::text::jsonb, updated_at = now() \
                 WHERE tenant_id = $1 AND modifier_group_id = $2 \
                 AND xmin::text = $13 RETURNING xmin::text",
                &[
                    &group.tenant_id,
                    &group.modifier_group_id,
                    &group.name,
                    &group.min_select,
                    &group.max_select,
                    &group.member_item_ids_json,
                    &group.attached_item_ids_json,
                    &group.status,
                    &group.pricing_mode,
                    &group.split,
                    &group.kitchen_only,
                    &group.name_translations_json,
                    &expected,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            replace_group_links(
                &transaction,
                &group.tenant_id,
                &group.modifier_group_id,
                &write,
            )
            .await?;
            transaction.commit().await.map_err(unavailable)?;
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = transaction
            .query_opt(
                "SELECT 1 FROM catalog_modifier_groups WHERE tenant_id = $1 AND modifier_group_id = $2",
                &[&group.tenant_id, &group.modifier_group_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- menus (tenant-scoped) ---

    /// Inserts a menu, with an optional parent.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_menu(
        &self,
        menu_id: &str,
        tenant_id: &str,
        name: &str,
        parent_menu_id: Option<&str>,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_menus (menu_id, tenant_id, name, parent_menu_id) \
                 VALUES ($1, $2, $3, $4) \
                 RETURNING xmin::text",
                &[&menu_id, &tenant_id, &name, &parent_menu_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a tenant's menus, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_menus(&self, tenant_id: &str) -> Result<Vec<CatalogMenuRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT menu_id, tenant_id, name, parent_menu_id, status, xmin::text FROM catalog_menus \
                 WHERE tenant_id = $1 ORDER BY created_at DESC",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogMenuRow {
                menu_id: row.get(0),
                tenant_id: row.get(1),
                name: row.get(2),
                parent_menu_id: row.get(3),
                status: row.get(4),
                version: row.get(5),
            })
            .collect())
    }

    /// Renames a menu, (re)sets its parent and status, within its tenant. Applies only if the row is
    /// still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_menu(
        &self,
        tenant_id: &str,
        menu_id: &str,
        name: &str,
        parent_menu_id: Option<&str>,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_menus SET name = $3, parent_menu_id = $4, status = $5, updated_at = now() \
                 WHERE tenant_id = $1 AND menu_id = $2 \
                 AND xmin::text = $6 RETURNING xmin::text",
                &[&tenant_id, &menu_id, &name, &parent_menu_id, &status, &expected],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_menus WHERE tenant_id = $1 AND menu_id = $2",
                &[&tenant_id, &menu_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- menu sections (tenant-scoped, within a menu) ---

    /// Inserts a menu section.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails.
    pub async fn insert_menu_section(
        &self,
        menu_section_id: &str,
        tenant_id: &str,
        menu_id: &str,
        name: &str,
        sort: i32,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO catalog_menu_sections \
                 (menu_section_id, tenant_id, menu_id, name, sort) VALUES ($1, $2, $3, $4, $5) \
                 RETURNING xmin::text",
                &[&menu_section_id, &tenant_id, &menu_id, &name, &sort],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists a menu's sections within a tenant, by sort then id.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_menu_sections(
        &self,
        tenant_id: &str,
        menu_id: &str,
    ) -> Result<Vec<CatalogMenuSectionRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT menu_section_id, tenant_id, menu_id, name, sort, status, xmin::text \
                 FROM catalog_menu_sections WHERE tenant_id = $1 AND menu_id = $2 \
                 ORDER BY sort ASC, menu_section_id ASC",
                &[&tenant_id, &menu_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogMenuSectionRow {
                menu_section_id: row.get(0),
                tenant_id: row.get(1),
                menu_id: row.get(2),
                name: row.get(3),
                sort: row.get(4),
                status: row.get(5),
                version: row.get(6),
            })
            .collect())
    }

    /// Renames a menu section, sets its sort and status, within its tenant. Applies only if the row is
    /// still at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_menu_section(
        &self,
        tenant_id: &str,
        menu_section_id: &str,
        name: &str,
        sort: i32,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_menu_sections SET name = $3, sort = $4, status = $5, \
                 updated_at = now() WHERE tenant_id = $1 AND menu_section_id = $2 \
                 AND xmin::text = $6 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &menu_section_id,
                    &name,
                    &sort,
                    &status,
                    &expected,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_menu_sections WHERE tenant_id = $1 AND menu_section_id = $2",
                &[&tenant_id, &menu_section_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    // --- placements (tenant-scoped, keyed by (menu_id, menu_item_id)) ---

    /// Inserts a placement, refusing if one already holds its `(menu_id, menu_item_id)` pair.
    /// `prices_json` is the price list as JSON text, cast into the `jsonb` column.
    ///
    /// `ON CONFLICT DO NOTHING ... RETURNING` makes the refusal one round trip: no row back means
    /// the pair was taken. Before this the statement was an upsert, so adding an item already on a
    /// menu silently replaced its prices, section and availability.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn insert_placement(
        &self,
        tenant_id: &str,
        menu_id: &str,
        menu_item_id: &str,
        menu_section_id: Option<&str>,
        (prices_json, availability_json, list_prices_json): (&str, &str, &str),
        available: bool,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let inserted = connection
            .query_opt(
                "INSERT INTO catalog_placements \
                 (tenant_id, menu_id, menu_item_id, menu_section_id, prices, available, \
                  availability, list_prices) \
                 VALUES ($1, $2, $3, $4, $5::text::jsonb, $6, $7::text::jsonb, $8::text::jsonb) \
                 ON CONFLICT (menu_id, menu_item_id) DO NOTHING \
                 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &menu_id,
                    &menu_item_id,
                    &menu_section_id,
                    &prices_json,
                    &available,
                    &availability_json,
                    &list_prices_json,
                ],
            )
            .await
            .map_err(unavailable)?;
        Ok(inserted.map(|row| row.get(0)))
    }

    /// Replaces a placement's section, prices, availability and windows, only at `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn update_placement_at(
        &self,
        tenant_id: &str,
        menu_id: &str,
        menu_item_id: &str,
        menu_section_id: Option<&str>,
        (prices_json, availability_json, list_prices_json): (&str, &str, &str),
        available: bool,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE catalog_placements SET \
                  menu_section_id = $4, prices = $5::text::jsonb, available = $6, \
                  availability = $8::text::jsonb, list_prices = $9::text::jsonb, updated_at = now() \
                 WHERE tenant_id = $1 AND menu_id = $2 AND menu_item_id = $3 \
                 AND xmin::text = $7 RETURNING xmin::text",
                &[
                    &tenant_id,
                    &menu_id,
                    &menu_item_id,
                    &menu_section_id,
                    &prices_json,
                    &available,
                    &expected,
                    &availability_json,
                    &list_prices_json,
                ],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM catalog_placements \
                 WHERE tenant_id = $1 AND menu_id = $2 AND menu_item_id = $3",
                &[&tenant_id, &menu_id, &menu_item_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }

    /// Lists a menu's placements within a tenant, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_placements(
        &self,
        tenant_id: &str,
        menu_id: &str,
    ) -> Result<Vec<CatalogPlacementRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, menu_id, menu_item_id, menu_section_id, prices::text, \
                 available, xmin::text, availability::text, list_prices::text \
                 FROM catalog_placements WHERE tenant_id = $1 AND menu_id = $2 \
                 ORDER BY created_at DESC",
                &[&tenant_id, &menu_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| CatalogPlacementRow {
                tenant_id: row.get(0),
                menu_id: row.get(1),
                menu_item_id: row.get(2),
                menu_section_id: row.get(3),
                prices_json: row.get(4),
                available: row.get(5),
                version: row.get(6),
                availability_json: row.get(7),
                list_prices_json: row.get(8),
            })
            .collect())
    }

    /// Removes an item from a menu, within its tenant. Returns whether a row was found and removed.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete_placement(
        &self,
        tenant_id: &str,
        menu_id: &str,
        menu_item_id: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let changed = connection
            .execute(
                "DELETE FROM catalog_placements \
                 WHERE tenant_id = $1 AND menu_id = $2 AND menu_item_id = $3",
                &[&tenant_id, &menu_id, &menu_item_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(changed == 1)
    }
}

/// Reads one catalog item out of a query result.
///
/// Shared by the whole-set and paged reads so their column order cannot drift: the paged query
/// appends the count after them and this reads the item's columns, so a column added at the *front* of
/// either breaks both together rather than silently mismatching one.
fn catalog_item_row(row: &tokio_postgres::Row) -> CatalogItemRow {
    CatalogItemRow {
        menu_item_id: row.get(0),
        tenant_id: row.get(1),
        name: row.get(2),
        name_translations: row.get(3),
        tax_class_id: row.get(4),
        item_category_id: row.get(5),
        item_subcategory_id: row.get(6),
        course_id: row.get(7),
        image_ref: row.get(8),
        status: row.get(9),
        version: row.get(10),
        codes: row.get(11),
        kind: row.get(12),
        combo_tax_mode: row.get(13),
        combo_component_void: row.get(14),
    }
}

#[cfg(test)]
mod tests {
    use super::{CATALOG_ITEM_ORDER, ItemOrder, catalog_item_order};

    /// Every order this adapter can produce is *total*, because each ends in the primary key.
    ///
    /// This test exists because the `EXPLAIN` guards in the integration suite cannot see it. Those
    /// assert the plan of a query *they* write, so they catch migration 0043 or 0044 being dropped —
    /// but if the adapter's own `ORDER BY` lost its tiebreaker they would keep passing, and so would
    /// the page-partition tests: with the index present, the index walk supplies the missing order
    /// for free. Verified by mutation — removing `menu_item_id` from the name fragment passed every
    /// other test in the tree and only this one caught it.
    ///
    /// Asserting the property rather than the six literals means a variant added later is covered
    /// the day it is written.
    #[test]
    fn every_order_ends_in_the_primary_key_so_a_window_over_it_is_unambiguous() {
        for order in [ItemOrder::Newest, ItemOrder::Name, ItemOrder::Status] {
            for descending in [false, true] {
                let fragment = catalog_item_order(order, descending);
                assert!(
                    fragment.ends_with("menu_item_id ASC")
                        || fragment.ends_with("menu_item_id DESC"),
                    "{order:?} descending={descending} must break ties on the primary key, \
                     or LIMIT/OFFSET over it can repeat or skip a row; got {fragment:?}",
                );
            }
        }
    }

    /// Reversing an order reverses its tiebreaker too, so a descending page is the exact reverse of
    /// the ascending one rather than a different total order sharing a first column.
    #[test]
    fn reversing_an_order_reverses_every_column_of_it() {
        for order in [ItemOrder::Newest, ItemOrder::Name, ItemOrder::Status] {
            let forward = catalog_item_order(order, false);
            let backward = catalog_item_order(order, true);
            assert_eq!(
                forward.matches("ASC").count() + forward.matches("DESC").count(),
                backward.matches("ASC").count() + backward.matches("DESC").count(),
                "{order:?} names the same number of columns in both directions",
            );
            assert_eq!(
                forward.matches("ASC").count(),
                backward.matches("DESC").count(),
                "{order:?}: every column that ascends forward descends backward",
            );
        }
    }

    /// The whole-set read's order is the paged read's default, and they are one string.
    ///
    /// A page must be a window onto the same sequence the whole-set read returns. If these drifted,
    /// "page 2" would name rows from an order nothing else uses.
    #[test]
    fn the_whole_set_order_is_the_paged_default() {
        assert_eq!(
            CATALOG_ITEM_ORDER,
            catalog_item_order(ItemOrder::Newest, false)
        );
    }
}
