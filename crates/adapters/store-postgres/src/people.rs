// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Employees over PostgreSQL (Track M1, [ADR-0070](../../../../docs/adr/0070-people-and-access.md)).
//!
//! One tenant-scoped row per person. This adapter keeps only the SQL and returns plain rows;
//! `pos-cloud` implements its `EmployeeStore` seam over this type. Tenant scoping is the explicit
//! `WHERE tenant_id = $1` filter every cloud adapter carries (the server connects as the trusted pool
//! owner, which bypasses RLS; the migration's policy is the belt-and-suspenders second line). Its
//! methods use distinct verbs from the seam (`insert`/`fetch`/`set`) so the seam impl calls the SQL
//! and never itself.
//!
//! The PIN is **set/reset, never returned over the API**: [`set_pin`](PostgresPeople::set_pin) stores
//! an Argon2id PHC hash the caller computed, and [`pin_phc`](PostgresPeople::pin_phc) reads it back
//! only for the trusted publish path and tests. A list/read never selects `pin_phc` — only whether it
//! is set (`has_pin`).

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{
    RowUpdate, already_exists_or_unavailable, pool_unavailable, unavailable, window_total,
};

mod leavers;
mod role_writes;

pub use leavers::StaffErasure;
pub use role_writes::RoleTemplateWrite;

/// An employee as listed — identity, code, status, and whether a PIN is set. Never the PIN hash.
#[derive(Clone, Debug)]
pub struct EmployeeRow {
    /// The employee id (a ULID string).
    pub id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The staff/badge code, unique within the tenant.
    pub code: String,
    /// The person's name.
    pub name: String,
    /// `active` or `archived`.
    pub status: String,
    /// Whether a sign-in PIN is set (`pin_phc IS NOT NULL`).
    pub has_pin: bool,
    /// Whether the name and the code were masked, for good (ADR-0362): both then read as the id.
    pub masked: bool,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// The columns a read returns, in a stable order matching [`employee_row`]. `pin_phc` is deliberately
/// absent — reads expose only `pin_phc IS NOT NULL AS has_pin`, never the hash.
const EMPLOYEE_COLUMNS: &str = "id, tenant_id, code, name, status, (pin_phc IS NOT NULL) AS has_pin, xmin::text, \
     (masked_at IS NOT NULL) AS masked";

/// The order every employee read imposes, newest first — and *total*, because it ends in `id`, the
/// table's primary key.
///
/// The tiebreaker is what the paged read needs and what this order was missing. PostgreSQL's `now()`
/// is **transaction** time, so every row one transaction inserts carries the identical `created_at`
/// ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md) decision 9): a CSV import of a hundred
/// staff gives a hundred rows one instant, `created_at DESC` alone does not order them, and a
/// `LIMIT`/`OFFSET` window over a non-total order can return a row on two pages or on neither.
///
/// One const rather than a literal per query, so the unpaged read and the page cannot drift onto
/// different sequences — which would make "page 2" name rows from an order nothing else uses.
/// Which order a roster read imposes. `pos-cloud`'s `EmployeeSort` maps onto this in one place.
///
/// Its own enum rather than a string from the caller, for the reason `ItemOrder` gives: the
/// `ORDER BY` fragments are the one place a SQL injection could live, so they are `&'static str`
/// literals selected by an exhaustive match and nothing else. `clippy::wildcard_enum_match_arm` is
/// denied workspace-wide, so a new variant breaks the mapping at compile time rather than silently
/// falling back to the default.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EmployeeOrder {
    /// By `created_at` — newest first when not reversed, and the roster's long-standing order.
    #[default]
    Newest,
    /// By `name`, alphabetically when not reversed.
    Name,
    /// By staff `code`, which is what a badge carries and what an operator often sorts by.
    Code,
}

/// The `ORDER BY` for one order and direction — always total, and always a literal.
///
/// Every variant ends in `id`, the primary key, because none of the leading columns orders rows on
/// its own: `created_at` is transaction time (decision 9), and two employees can share a `name`.
/// `code` is in fact unique per tenant, so its tiebreaker never fires — it is written anyway, so
/// that the totality rule holds by construction here rather than by a reader remembering which
/// column happens to have a unique index behind it.
///
/// The tiebreaker flips with the direction, so a reversed page really is the reverse of the forward
/// one rather than a different total order that shares a first column.
const fn employee_order(order: EmployeeOrder, descending: bool) -> &'static str {
    match (order, descending) {
        (EmployeeOrder::Newest, false) => "ORDER BY created_at DESC, id DESC",
        (EmployeeOrder::Newest, true) => "ORDER BY created_at ASC, id ASC",
        (EmployeeOrder::Name, false) => "ORDER BY name ASC, id ASC",
        (EmployeeOrder::Name, true) => "ORDER BY name DESC, id DESC",
        (EmployeeOrder::Code, false) => "ORDER BY code ASC, id ASC",
        (EmployeeOrder::Code, true) => "ORDER BY code DESC, id DESC",
    }
}

/// The order the whole-roster read imposes, and the paged read's default.
///
/// Derived from [`employee_order`] rather than written twice: a page has to be a window onto the
/// *same* sequence the unpaged read returns, and an `ORDER BY` that drifted on one of them would
/// make "page 2" name rows from a sequence nothing else uses.
const EMPLOYEE_ORDER: &str = employee_order(EmployeeOrder::Newest, false);

/// The paged read's optional filter: a case-insensitive substring of the person's **name or staff
/// code**, or everything when the parameter is `NULL`.
///
/// Both columns, because those are the two handles an operator has on someone they are looking for:
/// a name they were told, or the code on a badge. Neither alone would answer half the searches an
/// assign picker gets.
///
/// **Not `pin_phc`.** It is not selected by any read, and matching a substring against an Argon2id
/// hash would be meaningless even if it were — the only thing such a predicate could do is leak
/// timing about a secret.
///
/// `position(lower($n) in lower(col))` rather than `ILIKE`, so `%` and `_` in what the operator
/// typed are characters and not wildcards — the same choice, for the same reason, as the catalog
/// item search. It cannot use `employees_code_key`: a substring match is not a prefix match. That is
/// acceptable here in a way it would not be on the event tables, because the predicate runs over one
/// tenant's employees — hundreds of rows that `employees_by_tenant_newest` has already narrowed to —
/// not over a table that grows with traffic.
const EMPLOYEE_SEARCH: &str = "($2::text IS NULL \
       OR position(lower($2) in lower(name)) > 0 \
       OR position(lower($2) in lower(code)) > 0)";

/// The employee store over a shared pool. Built by [`PostgresStore::people`](crate::PostgresStore::people).
#[derive(Clone, Debug)]
pub struct PostgresPeople {
    pub(crate) pool: Pool,
}

impl PostgresPeople {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Inserts an employee (no PIN yet).
    ///
    /// # Errors
    ///
    /// [`PortError::already_exists`] if the tenant already has an employee with that `code` (the
    /// `employees_code_key` index), naming the staff code and never its value, and
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails otherwise.
    pub async fn insert(
        &self,
        id: &str,
        tenant_id: &str,
        code: &str,
        name: &str,
    ) -> Result<String, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "INSERT INTO employees (id, tenant_id, code, name) VALUES ($1, $2, $3, $4) \
                 RETURNING xmin::text",
                &[&id, &tenant_id, &code, &name],
            )
            .await
            .map_err(|error| {
                already_exists_or_unavailable(
                    error,
                    "the staff code is already in use in the tenant",
                )
            })?;
        Ok(row.get(0))
    }

    /// Lists a tenant's employees, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch(&self, tenant_id: &str) -> Result<Vec<EmployeeRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {EMPLOYEE_COLUMNS} FROM employees \
                     WHERE tenant_id = $1 {EMPLOYEE_ORDER}"
                ),
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(employee_row).collect())
    }

    /// One page of a tenant's employees matching `search`, newest first, with how many matched.
    ///
    /// The same columns and the same order as [`fetch`](Self::fetch), so a page is a window onto the
    /// sequence that read returns — including the same deliberate absence of `pin_phc`. Paging
    /// changes how much of a tenant's roster crosses the wire at once; it changes no field
    /// ([ADR-0070](../../../../docs/adr/0070-people-and-access.md) is what decides which fields a read
    /// exposes, and this does not touch it).
    ///
    /// `count(*) OVER()` rides on the windowed `SELECT`: one round trip, one snapshot, so the count
    /// cannot disagree with the page it labels. `employees_by_tenant_newest` (migration 0045) carries
    /// the whole order, so neither the window nor the count needs a sort above the scan.
    ///
    /// The one case that needs a second statement is an *empty* window — a page past the end, or a
    /// roster that shrank under a pager sitting on page four. `count(*) OVER()` has no row to ride
    /// on there, and reporting `0` would tell the caller the tenant has no staff. [`window_total`]
    /// is where that case is handled, for this read and every other paged read in the adapter.
    ///
    /// `search` narrows on [`EMPLOYEE_SEARCH`], and the total narrows with it: the count answers
    /// "how many matched", not "how big is the roster", because that is the number a pager over the
    /// results has to size itself from. The order does not affect the count — the same rows match
    /// either way, so only *which* page they land on changes.
    ///
    /// `order`/`descending` pick one of [`employee_order`]'s literals. `employees_by_tenant_newest`
    /// (0045) covers the default and `employees_by_tenant_name` (0046) the name order; the code
    /// order rides `employees_code_key` (0023). Every one of them is walked rather than sorted, in
    /// both directions, because a btree scans backwards as cheaply as forwards.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_page(
        &self,
        tenant_id: &str,
        search: Option<&str>,
        order: EmployeeOrder,
        descending: bool,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<EmployeeRow>, i64), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let order_by = employee_order(order, descending);
        let rows = connection
            .query(
                &format!(
                    "SELECT {EMPLOYEE_COLUMNS}, count(*) OVER() FROM employees \
                     WHERE tenant_id = $1 AND {EMPLOYEE_SEARCH} \
                     {order_by} LIMIT $3 OFFSET $4"
                ),
                &[&tenant_id, &search, &limit, &offset],
            )
            .await
            .map_err(unavailable)?;
        // Every row carries the same headcount — but an empty window carries no row to read it off,
        // and `0` is then a wrong answer rather than a missing one: it says the tenant has nobody,
        // when what happened is that the caller asked past the end of a roster that does have
        // people. The pager on the other side reads this number to decide how many pages exist, so
        // it gets counted properly. One extra round trip, only on the path that returned nothing.
        let total = window_total(
            &connection,
            &rows,
            &format!("SELECT count(*) FROM employees WHERE tenant_id = $1 AND {EMPLOYEE_SEARCH}"),
            &[&tenant_id, &search],
        )
        .await?;
        Ok((rows.iter().map(employee_row).collect(), total))
    }

    /// Reads one employee within its tenant, or `None` if there is no such id.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_one(
        &self,
        tenant_id: &str,
        id: &str,
    ) -> Result<Option<EmployeeRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {EMPLOYEE_COLUMNS} FROM employees WHERE tenant_id = $1 AND id = $2"
                ),
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(employee_row))
    }

    /// Renames an employee and sets their status, within their tenant. Applies only if the row is still at `expected`.
    /// Archiving drops the PIN's hash in the same write (ADR-0362 decision 1) and notes when. A masked
    /// person is never written again.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set(
        &self,
        tenant_id: &str,
        id: &str,
        name: &str,
        status: &str,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let updated = connection
            .query_opt(
                "UPDATE employees SET name = $3, status = $4, \
                 pin_phc = CASE WHEN $4 = 'active' THEN pin_phc END, \
                 archived_at = CASE WHEN $4 = 'archived' THEN COALESCE(archived_at, now()) END, \
                 updated_at = now() \
                 WHERE tenant_id = $1 AND id = $2 \
                 AND xmin::text = $5 AND masked_at IS NULL RETURNING xmin::text",
                &[&tenant_id, &id, &name, &status, &expected],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = updated {
            return Ok(RowUpdate::Updated(row.get(0)));
        }
        let present = connection
            .query_opt(
                "SELECT 1 FROM employees WHERE tenant_id = $1 AND id = $2",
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

    /// Sets (or resets) an active employee's PIN to the given Argon2id PHC hash, within their tenant.
    /// Returns whether a row changed: none does for an archived person (ADR-0362 decision 1).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn set_pin(
        &self,
        tenant_id: &str,
        id: &str,
        pin_phc: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let changed = connection
            .execute(
                "UPDATE employees SET pin_phc = $3, updated_at = now() \
                 WHERE tenant_id = $1 AND id = $2 AND status = 'active'",
                &[&tenant_id, &id, &pin_phc],
            )
            .await
            .map_err(unavailable)?;
        Ok(changed == 1)
    }

    /// The stored Argon2id PHC hash of an employee's PIN, or `None` if unknown or unset. For the
    /// trusted publish path and tests only.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn pin_phc(&self, tenant_id: &str, id: &str) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT pin_phc FROM employees WHERE tenant_id = $1 AND id = $2",
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.and_then(|row| row.get::<_, Option<String>>(0)))
    }
}

/// Reads one queried row into an [`EmployeeRow`]. The column order matches [`EMPLOYEE_COLUMNS`].
fn employee_row(row: &tokio_postgres::Row) -> EmployeeRow {
    EmployeeRow {
        id: row.get(0),
        tenant_id: row.get(1),
        code: row.get(2),
        name: row.get(3),
        status: row.get(4),
        has_pin: row.get(5),
        version: row.get(6),
        masked: row.get(7),
    }
}

/// A role template as listed — identity, name, its two permission-id sets (each as the JSON text
/// stored in its `jsonb` column), and status
/// ([ADR-0070](../../../../docs/adr/0070-people-and-access.md)).
#[derive(Clone, Debug)]
pub struct RoleTemplateRow {
    /// The role-template id (a ULID string).
    pub id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The role name, unique within the tenant.
    pub name: String,
    /// The permission ids the role grants directly, as the JSON array text stored in the `jsonb`
    /// column.
    pub permissions_json: String,
    /// The permission ids the role grants only with another person's approval, as the JSON array
    /// text stored in the `jsonb` column — never one also in [`Self::permissions_json`]
    /// ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)
    /// decision 4, migration 0074).
    pub permissions_with_approval_json: String,
    /// `active` or `archived`.
    pub status: String,
    /// How much this role may discount without a manager, in the currency's minor unit, or `None`
    /// when the tenant has configured no ceiling. `None` and `Some(0)` both mean no discount goes
    /// through today; they are kept apart because the first is an absence and the second is a
    /// policy, and a console that could not tell them apart would have to invent a number.
    pub discount_ceiling_minor: Option<i64>,
    /// The role's ceilings by currency, as the JSON array text of `{currency_code, amount_minor}`
    /// stored in the `jsonb` column (migration 0123,
    /// [ADR-0303](../../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)).
    pub discount_ceilings_json: String,
    /// The version the row was read at, for a conditional write
    /// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). Opaque: this is
    /// `xmin::text`, and nothing above this crate may assume that.
    pub version: String,
}

/// The role-template columns a read returns; both permission lists are read as their `jsonb` text.
const ROLE_TEMPLATE_COLUMNS: &str = "id, tenant_id, name, permissions::text, \
     permissions_with_approval::text, status, discount_ceiling_minor, xmin::text, \
     discount_ceilings::text";

/// An assignment as listed — identity plus the three ids it binds.
#[derive(Clone, Debug)]
pub struct AssignmentRow {
    /// The assignment id (a ULID string).
    pub id: String,
    /// The owning tenant.
    pub tenant_id: String,
    /// The assigned employee.
    pub employee_id: String,
    /// What the assignment reaches: `STORE`, a row of `employee_store_assignments`, or `STORE_GROUP`
    /// or `TENANT`, a row of `employee_scope_assignments` (migration 0077).
    pub scope_kind: String,
    /// The store, for a `STORE` row; `None` otherwise.
    pub store_id: Option<String>,
    /// The group, for a `STORE_GROUP` row; `None` otherwise.
    pub store_group_id: Option<String>,
    /// The role it grants wherever it reaches.
    pub role_template_id: String,
    /// The assigned person's name, resolved by the join. `None` only if no employee row matches.
    pub employee_name: Option<String>,
    /// The assigned person's staff code, resolved by the join. `None` on the same terms as the name.
    pub employee_code: Option<String>,
}

/// The assignment columns a read returns, qualified for [`ASSIGNMENT_JOIN`] and in
/// [`assignment_row`]'s order. `create_time` is qualified at every call site like the ids, so each
/// read says which row it orders by: the joined employee row carries a timestamp of its own.
const ASSIGNMENT_COLUMNS: &str = "a.id, a.tenant_id, a.employee_id, a.scope_kind, a.store_id, \
     a.store_group_id, a.role_template_id, e.name, e.code";

/// The `FROM` every assignment read uses: the grants of every scope, with the assigned person
/// joined in.
///
/// **Both tables, as one.** A one-store grant is a row of `employee_store_assignments` (0024) and a
/// wider one a row of `employee_scope_assignments` (0077,
/// [ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 3).
/// The `UNION ALL` gives every read the same columns from either, with `scope_kind` saying which, so
/// a filter on `a.tenant_id` or `a.employee_id` reaches both tables in one statement. An id names one
/// row in one table: both are ULIDs minted per assignment.
///
/// Resolving the name here rather than in the caller is what lets the console show who an assignment
/// belongs to without reading the tenant's whole roster to look the id up — the read that stops
/// working once the roster is paged
/// ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md), B3-4). A store's assignments are tens of
/// rows and the join is on the employees' primary key, so this costs an index lookup per row and no
/// second query.
///
/// **`LEFT`, not `INNER`.** Neither assignment table declares a foreign key to `employees`
/// (migrations 0024 and 0077 have none, and nothing since adds one), so nothing in the schema stops
/// an assignment outliving the row it points at. An inner join would drop such a row from the list —
/// turning a data problem into an invisible one, and quietly removing a grant the operator can still
/// see the effects of. A left join surfaces it with no name, which the console renders as the raw id,
/// exactly what it did before this read resolved anything.
///
/// **Personal data (T1).** `name` and `code` are the employee record's, so this read now returns
/// personal data where it used to return only ids
/// ([ADR-0070](../../../../docs/adr/0070-people-and-access.md)). That is a redistribution, not an
/// expansion: the caller reaches this behind `console.people.manage`, the same gate that lets them
/// read the roster itself, and the console screen already displayed the name — by fetching the whole
/// roster to find it. Nothing new is exposed, to nobody new, and `pin_phc` is not selected here any
/// more than it is anywhere else.
const ASSIGNMENT_JOIN: &str = "(SELECT id, tenant_id, employee_id, 'STORE' AS scope_kind, store_id, \
         NULL::text AS store_group_id, role_template_id, created_at AS create_time \
       FROM employee_store_assignments \
     UNION ALL \
     SELECT assignment_id, tenant_id, employee_id, scope_kind, NULL::text, store_group_id, \
         role_template_id, create_time \
       FROM employee_scope_assignments) a \
     LEFT JOIN employees e ON e.id = a.employee_id AND e.tenant_id = a.tenant_id";

impl PostgresPeople {
    /// Inserts a role template, each of its permission sets given as JSON array text cast into its
    /// `jsonb` column, with no ceilings by currency: [`Self::insert_role`] with none.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the insert fails (including a
    /// duplicate `(tenant_id, name)`).
    pub async fn insert_role_template(
        &self,
        id: &str,
        tenant_id: &str,
        name: &str,
        permissions_json: &str,
        permissions_with_approval_json: &str,
        discount_ceiling_minor: Option<i64>,
    ) -> Result<String, PortError> {
        let write = RoleTemplateWrite {
            name,
            permissions_json,
            permissions_with_approval_json,
            discount_ceiling_minor,
            discount_ceilings_json: None,
        };
        self.insert_role(id, tenant_id, &write).await
    }

    /// Lists a tenant's role templates, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_role_templates(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<RoleTemplateRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {ROLE_TEMPLATE_COLUMNS} FROM role_templates \
                     WHERE tenant_id = $1 ORDER BY created_at DESC"
                ),
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(role_template_row).collect())
    }

    /// Reads one role template within its tenant, or `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_role_template(
        &self,
        tenant_id: &str,
        id: &str,
    ) -> Result<Option<RoleTemplateRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {ROLE_TEMPLATE_COLUMNS} FROM role_templates \
                     WHERE tenant_id = $1 AND id = $2"
                ),
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(role_template_row))
    }

    /// Updates a role template's name, both permission sets, ceiling and status, keeping its
    /// ceilings by currency: [`Self::update_role`] with none. Applies only if the row is still at
    /// `expected`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    #[expect(
        clippy::too_many_arguments,
        reason = "a role row is a flat record of primitive columns plus the version it is written \
                  at; a params struct would only re-list them"
    )]
    pub async fn set_role_template(
        &self,
        tenant_id: &str,
        id: &str,
        name: &str,
        permissions_json: &str,
        permissions_with_approval_json: &str,
        status: &str,
        discount_ceiling_minor: Option<i64>,
        expected: &str,
    ) -> Result<RowUpdate, PortError> {
        let write = RoleTemplateWrite {
            name,
            permissions_json,
            permissions_with_approval_json,
            discount_ceiling_minor,
            discount_ceilings_json: None,
        };
        self.update_role(tenant_id, id, &write, status, expected)
            .await
    }

    /// Inserts an assignment binding an employee to a store with a role.
    ///
    /// # Errors
    ///
    /// [`PortError::already_exists`] if the employee is already assigned to that store (the
    /// `employee_store_assignments_unique` index), and [`PortError::unavailable`] if the database
    /// cannot be reached or the insert fails otherwise.
    pub async fn insert_assignment(
        &self,
        id: &str,
        tenant_id: &str,
        employee_id: &str,
        store_id: &str,
        role_template_id: &str,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO employee_store_assignments \
                 (id, tenant_id, employee_id, store_id, role_template_id) \
                 VALUES ($1, $2, $3, $4, $5)",
                &[&id, &tenant_id, &employee_id, &store_id, &role_template_id],
            )
            .await
            .map_err(|error| {
                already_exists_or_unavailable(
                    error,
                    "the employee is already assigned to that store",
                )
            })?;
        Ok(())
    }

    /// Inserts an assignment that reaches a store group (`scope_kind` `STORE_GROUP`, with
    /// `store_group_id`) or every store of the tenant (`TENANT`, with none)
    /// ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)
    /// decision 3).
    ///
    /// # Errors
    ///
    /// [`PortError::already_exists`] if the employee is already assigned to that group, or already
    /// tenant-wide (the two partial unique indexes, one per scope), and [`PortError::unavailable`] if
    /// the database cannot be reached or the insert fails otherwise.
    pub async fn insert_scope_assignment(
        &self,
        id: &str,
        tenant_id: &str,
        employee_id: &str,
        scope_kind: &str,
        store_group_id: Option<&str>,
        role_template_id: &str,
    ) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "INSERT INTO employee_scope_assignments \
                 (assignment_id, tenant_id, employee_id, scope_kind, store_group_id, role_template_id) \
                 VALUES ($1, $2, $3, $4, $5, $6)",
                &[
                    &id,
                    &tenant_id,
                    &employee_id,
                    &scope_kind,
                    &store_group_id,
                    &role_template_id,
                ],
            )
            .await
            .map_err(|error| {
                let duplicate = if scope_kind == "TENANT" {
                    "the employee is already assigned to every store"
                } else {
                    "the employee is already assigned to that store group"
                };
                already_exists_or_unavailable(error, duplicate)
            })?;
        Ok(())
    }

    /// Lists every assignment that reaches a store, newest first: the store's own, those naming a
    /// group the store is a member of, and the tenant-wide ones.
    ///
    /// The group membership is read in the same statement, so a store added to a group is reached
    /// by the group's assignments from the next read on.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_assignments_for_store(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<Vec<AssignmentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {ASSIGNMENT_COLUMNS} FROM {ASSIGNMENT_JOIN} \
                     WHERE a.tenant_id = $1 AND (a.store_id = $2 OR a.scope_kind = 'TENANT' \
                       OR (a.scope_kind = 'STORE_GROUP' AND a.store_group_id IN \
                         (SELECT m.group_id FROM store_group_members m \
                           WHERE m.tenant_id = $1 AND m.store_id = $2))) \
                     ORDER BY a.create_time DESC"
                ),
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(assignment_row).collect())
    }

    /// Whether the store is archived, and so publishes nobody (ADR-0362, amendment 1). A store the registry
    /// does not hold is not.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn store_is_archived(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM stores \
                 WHERE tenant_id = $1 AND store_id = $2 AND status = 'archived')",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    /// Lists the assignments that name a store group, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_assignments_for_group(
        &self,
        tenant_id: &str,
        store_group_id: &str,
    ) -> Result<Vec<AssignmentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {ASSIGNMENT_COLUMNS} FROM {ASSIGNMENT_JOIN} \
                     WHERE a.tenant_id = $1 AND a.scope_kind = 'STORE_GROUP' \
                       AND a.store_group_id = $2 \
                     ORDER BY a.create_time DESC"
                ),
                &[&tenant_id, &store_group_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(assignment_row).collect())
    }

    /// Lists the tenant-wide assignments, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_tenant_wide_assignments(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<AssignmentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {ASSIGNMENT_COLUMNS} FROM {ASSIGNMENT_JOIN} \
                     WHERE a.tenant_id = $1 AND a.scope_kind = 'TENANT' \
                     ORDER BY a.create_time DESC"
                ),
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(assignment_row).collect())
    }

    /// Lists a person's assignments of every scope, newest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_assignments_for_employee(
        &self,
        tenant_id: &str,
        employee_id: &str,
    ) -> Result<Vec<AssignmentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {ASSIGNMENT_COLUMNS} FROM {ASSIGNMENT_JOIN} \
                     WHERE a.tenant_id = $1 AND a.employee_id = $2 ORDER BY a.create_time DESC"
                ),
                &[&tenant_id, &employee_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(assignment_row).collect())
    }

    /// Lists the assignments that grant a role, of every scope, newest first — what reaches the
    /// stores archiving the role must tell at once
    /// ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)
    /// decision 7).
    ///
    /// No index serves `role_template_id`: the read is filtered within one tenant's grants — one
    /// per person per store they work at — and it runs when a role is archived, not on a hot path.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_assignments_for_role(
        &self,
        tenant_id: &str,
        role_template_id: &str,
    ) -> Result<Vec<AssignmentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT {ASSIGNMENT_COLUMNS} FROM {ASSIGNMENT_JOIN} \
                     WHERE a.tenant_id = $1 AND a.role_template_id = $2 \
                     ORDER BY a.create_time DESC"
                ),
                &[&tenant_id, &role_template_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(assignment_row).collect())
    }

    /// Reads one assignment of any scope within its tenant, or `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_assignment(
        &self,
        tenant_id: &str,
        id: &str,
    ) -> Result<Option<AssignmentRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT {ASSIGNMENT_COLUMNS} FROM {ASSIGNMENT_JOIN} \
                     WHERE a.tenant_id = $1 AND a.id = $2"
                ),
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(assignment_row))
    }

    /// Removes an assignment of any scope within its tenant. Returns whether a row was removed.
    ///
    /// One statement over both tables, so the answer is the one row the id names wherever it is.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn delete_assignment(&self, tenant_id: &str, id: &str) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let removed: i64 = connection
            .query_one(
                "WITH one_store AS ( \
                   DELETE FROM employee_store_assignments WHERE tenant_id = $1 AND id = $2 \
                   RETURNING 1), \
                 wider AS ( \
                   DELETE FROM employee_scope_assignments \
                   WHERE tenant_id = $1 AND assignment_id = $2 RETURNING 1) \
                 SELECT (SELECT count(*) FROM one_store) + (SELECT count(*) FROM wider)",
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?
            .get(0);
        Ok(removed == 1)
    }
}

/// Reads one queried row into a [`RoleTemplateRow`]. The column order matches [`ROLE_TEMPLATE_COLUMNS`].
fn role_template_row(row: &tokio_postgres::Row) -> RoleTemplateRow {
    RoleTemplateRow {
        id: row.get(0),
        tenant_id: row.get(1),
        name: row.get(2),
        permissions_json: row.get(3),
        permissions_with_approval_json: row.get(4),
        status: row.get(5),
        discount_ceiling_minor: row.get(6),
        version: row.get(7),
        discount_ceilings_json: row.get(8),
    }
}

/// Reads one queried row into an [`AssignmentRow`]. The column order matches [`ASSIGNMENT_COLUMNS`].
fn assignment_row(row: &tokio_postgres::Row) -> AssignmentRow {
    AssignmentRow {
        id: row.get(0),
        tenant_id: row.get(1),
        employee_id: row.get(2),
        scope_kind: row.get(3),
        store_id: row.get(4),
        store_group_id: row.get(5),
        role_template_id: row.get(6),
        employee_name: row.get(7),
        employee_code: row.get(8),
    }
}

#[cfg(test)]
mod tests {
    use super::{EMPLOYEE_COLUMNS, EMPLOYEE_ORDER};

    /// The roster order is *total*, because it ends in the primary key.
    ///
    /// This test exists because nothing else in the tree can see it. The integration suite's
    /// `EXPLAIN` guard asserts the plan of a query *it* writes, so it catches migration 0045 being
    /// dropped — but if this adapter's `ORDER BY` lost its tiebreaker the guard would keep passing,
    /// and so would the page-partition tests: with the index present, the index walk supplies the
    /// missing order for free. The same blind spot was found by mutation on the catalog fragments.
    #[test]
    fn the_roster_order_ends_in_the_primary_key_so_a_window_over_it_is_unambiguous() {
        assert!(
            EMPLOYEE_ORDER.ends_with("id DESC"),
            "the roster order must break ties on the primary key, or LIMIT/OFFSET over it can \
             repeat or skip a row when a transaction inserted several staff at once; got \
             {EMPLOYEE_ORDER:?}",
        );
        assert!(
            EMPLOYEE_ORDER.contains("created_at DESC"),
            "newest-first is still the order the roster is read in; got {EMPLOYEE_ORDER:?}",
        );
    }

    /// The read exposes `has_pin`, never the PIN hash.
    ///
    /// [ADR-0070](../../../../docs/adr/0070-people-and-access.md)'s rule, asserted here rather than
    /// trusted to a docstring: `pin_phc` reaches the API through no read, and the paged read added
    /// beside `fetch` shares this one column list precisely so it cannot acquire a field of its own.
    #[test]
    fn no_read_exposes_the_pin_hash() {
        assert!(
            EMPLOYEE_COLUMNS.contains("(pin_phc IS NOT NULL) AS has_pin"),
            "a read tells a caller whether a PIN is set; got {EMPLOYEE_COLUMNS:?}",
        );
        assert!(
            !EMPLOYEE_COLUMNS.contains("pin_phc,") && !EMPLOYEE_COLUMNS.ends_with("pin_phc"),
            "no read selects the hash itself; got {EMPLOYEE_COLUMNS:?}",
        );
    }
}
