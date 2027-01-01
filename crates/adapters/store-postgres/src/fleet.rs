// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The fleet read model over PostgreSQL ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md) slice 3).
//!
//! The console's one-glance answer to "is the fleet there, and is it in sync?" is a join, not a
//! table: a store's identity (`stores`), its liveness (`store_liveness`), its lease
//! (`store_lease`), its config drift
//! (`config_trees`), and its relay backlog (`order_queue`) each live in their own table, written by
//! their own path. This adapter reads them together, per tenant, and hands back a flat row; `pos-cloud`
//! implements its `FleetStore` seam over this type and derives online/offline at read time. Nothing is
//! written here — it is purely a read across four existing tables.
//!
//! Tenant scoping is the explicit `WHERE s.tenant_id = $1` filter every cloud adapter carries (the
//! server connects as the trusted pool owner, which bypasses RLS; the tables' policies are the
//! belt-and-suspenders second line). The relay backlog and published version are computed in SQL so
//! the console never pulls a store's whole config tree or order queue to answer a one-line summary.

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::registry::{STORE_COUNT, STORE_SEARCH};
use crate::store::{pool_unavailable, unavailable, window_total};

/// One store's fleet row: identity, liveness, config drift, and relay backlog, joined across the four
/// tables. Every liveness/backlog field is optional because a store may be registered but never yet
/// seen, un-configured, or have an empty queue.
#[derive(Clone, Debug)]
pub struct FleetStoreRow {
    /// The store id (a ULID string).
    pub store_id: String,
    /// The human name.
    pub name: String,
    /// `active` or `archived` (the registry status).
    pub status: String,
    /// Unix ms of the store's most recent contact (a config pull or a heartbeat), or `None` if it has
    /// never checked in.
    pub last_seen_at_ms: Option<i64>,
    /// Unix ms of the store's most recent *config pull* specifically, or `None`.
    pub last_config_pull_at_ms: Option<i64>,
    /// The config version the store reported holding on its last pull (a ULID string), or `None`.
    pub config_version_held: Option<String>,
    /// The store's currently-published config version (a ULID string), or `None` if nothing has been
    /// published to it.
    pub config_version_published: Option<String>,
    /// How many orders are queued and not yet reported by the store's POS.
    pub relay_backlog: i64,
    /// Unix ms the oldest still-pending queued order arrived, or `None` if the queue is empty.
    pub oldest_pending_at_ms: Option<i64>,
    /// The binary version the store last reported running (ADR-0078), or `None` if it has never
    /// reported.
    pub installed_version: Option<String>,
    /// Whether the store's last post-install self-test passed, or `None`.
    pub self_test_ok: Option<bool>,
    /// Unix ms of the store's most recent OTA report, or `None`.
    pub reported_at_ms: Option<i64>,
    /// How many events the store reported having committed and not yet published on its last
    /// heartbeat, or `None` if it has never said. Its *own* backlog — the opposite direction from
    /// `relay_backlog`, which counts orders queued *for* it.
    pub outbox_depth: Option<i64>,
    /// Unix ms of the heartbeat that reported `outbox_depth`, or `None`. Carried so a stale depth
    /// reads as stale rather than as current.
    pub outbox_reported_at_ms: Option<i64>,
    /// The lease generation the box last reported holding (ADR-0108), or `None` if it has never
    /// said. Read beside `lease_generation_authoritative`: the pair is what makes a **split**
    /// legible — a box that has been replaced looks nothing like one that is merely quiet, but only
    /// if both numbers are in front of the operator.
    pub lease_generation_held: Option<i64>,
    /// Unix ms of the heartbeat that reported it, or `None`.
    pub lease_reported_at_ms: Option<i64>,
    /// The store's authoritative lease generation (ADR-0108), or `None` if the cloud has never
    /// issued this store one — which is every store until an operator does, and reads as "no lease
    /// in force" rather than as generation `0`.
    pub lease_generation_authoritative: Option<i64>,
    /// Where the machine holding the authoritative generation runs, as the raw
    /// `EDGE_PLACEMENT_*` token ([ADR-0110](../../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    ///
    /// `Option`, not `String`, even though the column is `NOT NULL`: that default
    /// protects rows that *exist*, and `store_lease` is `LEFT JOIN`ed. A store nobody has ever
    /// bumped has no lease row at all, so the joined value is SQL `NULL` — which today is most of
    /// the fleet. Typing it `String` would panic in `row.get` on the commonest store there is.
    pub edge_placement: Option<String>,
    /// The generation the last bump displaced and nothing has yet proved drained, or `None`
    /// ([ADR-0110](../../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    ///
    /// `None` for three different stores — never bumped, no handover in flight, or a handover that
    /// settled — and that is fine here: none of the three has a machine owing events, which is the
    /// only question this column answers.
    pub superseded_generation: Option<i64>,
    /// Unix ms of the decision that this handover's outgoing machine is no longer needed, or `None`
    /// ([ADR-0110](../../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    ///
    /// Describes the *current* handover only: a bump clears it in the same statement that records
    /// the new `superseded_generation`, so it can never describe a machine still in the shop.
    pub retired_at: Option<i64>,
    /// The deciding admin's id, or `None`. An id and never an email — the audit trail carries the
    /// address, and this row is read by the fleet console.
    pub retired_by: Option<String>,
    /// Where in the world the machine holding the authoritative generation is — its ISO 3166-1
    /// alpha-2 country ([ADR-0114](../../../../docs/adr/0114-region-is-required-recorded-visible.md)),
    /// or `None`.
    ///
    /// `None` for three different stores, and all three are honest: one nobody has bumped (no lease
    /// row to join), one whose edge placement is in-store (the machine is in the shop and has no
    /// region), and one whose bump named no region.
    pub region_country: Option<String>,
    /// The place a person recognises, or `None`. Always present exactly when `region_country` is:
    /// the bump sets and clears the pair together and no statement touches one alone.
    pub region_label: Option<String>,
    /// The print-agent standings the store last reported, as the raw JSON array text
    /// ([ADR-0112](../../../../docs/adr/0112-print-agents.md)), or `None` if it never has.
    ///
    /// Read out as `text` rather than decoded here, for the reason every other JSON column in this
    /// crate is: the adapter moves the document and `pos-cloud` decides what it means. `NULL` is
    /// "never said" and `'[]'` is "said it has none" — a distinction the console depends on.
    pub print_agents: Option<String>,
    /// Unix ms of the heartbeat that reported them, or `None`. Carried so a stale list reads as
    /// stale rather than as current, exactly as `outbox_reported_at_ms` is.
    pub print_agents_reported_at_ms: Option<i64>,
    /// What the store's heartbeat last said about its package (ADR-0189): the
    /// version it runs, the configuration it refused, the package version that carried and why,
    /// and when it said so. All `None` until a heartbeat reports one.
    pub package_version_id: Option<String>,
    /// The configuration version the store last refused for its package.
    pub package_refused_config_version_id: Option<String>,
    /// The package version that configuration carried.
    pub package_refused_version_id: Option<String>,
    /// Why it was refused.
    pub package_refusal_reason: Option<String>,
    /// Unix ms of the heartbeat that reported the package.
    pub package_reported_at_ms: Option<i64>,
    /// What the store's heartbeat last said about config delivery (ADR-0195):
    /// `CONFIG_DELIVERY_WAKE` or `CONFIG_DELIVERY_POLL`. All five `None` until a heartbeat reports.
    pub config_delivery: Option<String>,
    /// How many wake-to-apply times the two figures below are drawn from.
    pub config_wake_samples: Option<i32>,
    /// Their 95th percentile, in milliseconds.
    pub config_wake_p95_ms: Option<i64>,
    /// The longest of them.
    pub config_wake_max_ms: Option<i64>,
    /// Unix ms of the heartbeat that reported them.
    pub config_wake_reported_at_ms: Option<i64>,
    /// Which package version each paired till last read (B7.3), as the JSON array
    /// the heartbeat sent, or `None` until a heartbeat reports.
    pub device_reads_json: Option<String>,
    /// Unix ms of the heartbeat that reported them.
    pub device_reads_reported_at_ms: Option<i64>,
    /// Bytes free on the store's database volume (ADR-0284); all three `None`
    /// until a heartbeat reports.
    pub disk_free_bytes: Option<i64>,
    /// The volume's size, in bytes.
    pub disk_total_bytes: Option<i64>,
    /// Unix ms of the heartbeat that reported them.
    pub disk_reported_at_ms: Option<i64>,
    /// The countries the store's release carries and the one published for it (ADR-0390), as the JSON the
    /// heartbeat sent, or `None` until a heartbeat reports.
    pub country_report_json: Option<String>,
}

/// The orders a page of the fleet comes in. Each is made total by the store id, and each puts the
/// stores that need somebody first when not reversed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FleetOrder {
    /// Newest store first when not reversed: the whole-set read's own order.
    #[default]
    Newest,
    /// By name.
    Name,
    /// By last contact, a store never heard from first. Online and offline part along it.
    LastSeen,
    /// A store not on its published configuration first.
    Config,
    /// By how many orders wait for the store.
    Backlog,
    /// By how many events the store has not shipped, one that never said first.
    Outbox,
    /// A store on the poll alone first, then one that never said.
    Delivery,
    /// A store that refused a package first, then one with a till on another version.
    Package,
    /// The fullest disk first, a store that never said last.
    Disk,
    /// By the release it runs.
    Installed,
    /// By its last self-test: never said, failed, passed.
    SelfTest,
    /// By its last release report, one that never reported first.
    Reported,
}

impl FleetOrder {
    /// What the page is ordered by, as a literal expression over [`FLEET_SELECT`]'s tables.
    const fn expression(self) -> &'static str {
        match self {
            Self::Newest => "s.created_at",
            Self::Name => "s.name",
            Self::LastSeen => "COALESCE(l.last_seen_at, 0)",
            Self::Config => "COALESCE(l.config_version_held = ct.head_version_id, false)",
            Self::Backlog => "COALESCE(b.pending_count, 0)",
            Self::Outbox => "COALESCE(l.outbox_depth, -1)",
            Self::Delivery => {
                "CASE l.config_delivery WHEN 'CONFIG_DELIVERY_POLL' THEN 0 \
                 WHEN 'CONFIG_DELIVERY_WAKE' THEN 2 ELSE 1 END"
            }
            Self::Package => {
                "CASE WHEN l.package_refused_config_version_id IS NOT NULL THEN 0 \
                 WHEN l.package_reported_at IS NOT NULL AND EXISTS (SELECT 1 \
                      FROM jsonb_array_elements(CASE jsonb_typeof(l.device_reads) \
                           WHEN 'array' THEN l.device_reads ELSE '[]'::jsonb END) AS till \
                      WHERE till->>'package_version_id' IS DISTINCT FROM l.package_version_id) \
                 THEN 1 ELSE 2 END"
            }
            Self::Disk => {
                "CASE WHEN l.disk_total_bytes > 0 \
                 THEN l.disk_free_bytes::numeric / l.disk_total_bytes ELSE 2 END"
            }
            Self::Installed => "COALESCE(l.installed_version, '')",
            Self::SelfTest => "COALESCE(l.self_test_ok::int, -1)",
            Self::Reported => "COALESCE(l.reported_at, 0)",
        }
    }

    /// The word SQL runs this order in: `Newest` alone starts from the high end.
    const fn direction(self, descending: bool) -> &'static str {
        if matches!(self, Self::Newest) == descending {
            "ASC"
        } else {
            "DESC"
        }
    }
}

/// The columns and joins shared by the list and the single-store read. `$1` is always the tenant.
/// The published version is the config tree's `head_version_id` column (ADR-0306), so no document
/// is read. The oldest-pending instant is cast to `bigint` (Unix ms) rather than returned as a timestamp,
/// so the row carries the same millisecond shape `store_liveness` does.
const FLEET_SELECT: &str = "SELECT \
     s.store_id, \
     s.name, \
     s.status, \
     l.last_seen_at, \
     l.last_config_pull_at, \
     l.config_version_held, \
     ct.head_version_id AS config_version_published, \
     COALESCE(b.pending_count, 0) AS relay_backlog, \
     b.oldest_pending_ms, \
     l.installed_version, \
     l.self_test_ok, \
     l.reported_at, \
     l.outbox_depth, \
     l.outbox_reported_at, \
     l.lease_generation, \
     l.lease_reported_at, \
     lease.generation AS lease_generation_authoritative, \
     lease.edge_placement, \
     lease.superseded_generation, \
     lease.retired_at, \
     lease.retired_by, \
     lease.region_country, \
     lease.region_label, \
     l.print_agents::text, \
     l.print_agents_reported_at, \
     l.package_version_id, \
     l.package_refused_config_version_id, \
     l.package_refused_version_id, \
     l.package_refusal_reason, \
     l.package_reported_at, \
     l.config_delivery, \
     l.config_wake_samples, \
     l.config_wake_p95_ms, \
     l.config_wake_max_ms, \
     l.config_wake_reported_at, \
     l.device_reads::text, \
     l.device_reads_reported_at, \
     l.disk_free_bytes, \
     l.disk_total_bytes, \
     l.disk_reported_at, \
     l.country_report::text";

/// Where [`FLEET_SELECT`]'s columns come from.
const FLEET_FROM: &str = "FROM stores s \
     LEFT JOIN store_liveness l ON l.tenant_id = s.tenant_id AND l.store_id = s.store_id \
     LEFT JOIN store_lease lease \
         ON lease.tenant_id = s.tenant_id AND lease.store_id = s.store_id \
     LEFT JOIN config_trees ct ON ct.tenant_id = s.tenant_id AND ct.store_id = s.store_id \
     LEFT JOIN ( \
         SELECT store_id, \
                count(*) AS pending_count, \
                (extract(epoch FROM min(created_at)) * 1000)::bigint AS oldest_pending_ms \
         FROM order_queue \
         WHERE tenant_id = $1 AND status = 'pending' \
         GROUP BY store_id \
     ) b ON b.store_id = s.store_id";

/// The fleet read model over a shared pool. Built by [`PostgresStore::fleet`](crate::PostgresStore::fleet).
#[derive(Clone, Debug)]
pub struct PostgresFleet {
    pool: Pool,
}

impl PostgresFleet {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Reads every store's fleet row for a tenant, newest store first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn list(&self, tenant_id: &str) -> Result<Vec<FleetStoreRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let sql = format!(
            "{FLEET_SELECT} {FLEET_FROM} WHERE s.tenant_id = $1 ORDER BY s.created_at DESC"
        );
        let rows = connection
            .query(&sql, &[&tenant_id])
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(fleet_row).collect())
    }

    /// The release each of a tenant's stores last reported, as `(store_id, release)`; a store that has
    /// reported none is left out.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn reported_releases(
        &self,
        tenant_id: &str,
    ) -> Result<Vec<(String, String)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT s.store_id, l.installed_version FROM stores s JOIN store_liveness l \
                 ON l.tenant_id = s.tenant_id AND l.store_id = s.store_id \
                 WHERE s.tenant_id = $1 AND l.installed_version IS NOT NULL",
                &[&tenant_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
    }

    /// One page of a tenant's fleet whose name holds `search`, in the order asked for, with how
    /// many stores matched (ADR-0098).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn list_page(
        &self,
        tenant_id: &str,
        search: Option<&str>,
        (order, descending): (FleetOrder, bool),
        (limit, offset): (i64, i64),
    ) -> Result<(Vec<FleetStoreRow>, i64), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let (expression, direction) = (order.expression(), order.direction(descending));
        let sql = format!(
            "{FLEET_SELECT}, count(*) OVER() {FLEET_FROM} WHERE s.tenant_id = $1 \
             AND {STORE_SEARCH} ORDER BY {expression} {direction}, s.store_id {direction} \
             LIMIT $3 OFFSET $4"
        );
        let rows = connection
            .query(&sql, &[&tenant_id, &search, &limit, &offset])
            .await
            .map_err(unavailable)?;
        let total = window_total(&connection, &rows, STORE_COUNT, &[&tenant_id, &search]).await?;
        Ok((rows.iter().map(fleet_row).collect(), total))
    }

    /// Reads one store's fleet row within its tenant, or `None` if the tenant has no such store.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn fetch_one(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<Option<FleetStoreRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let sql = format!("{FLEET_SELECT} {FLEET_FROM} WHERE s.tenant_id = $1 AND s.store_id = $2");
        let row = connection
            .query_opt(&sql, &[&tenant_id, &store_id])
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(fleet_row))
    }
}

/// Reads one queried row into a [`FleetStoreRow`]. The column order matches [`FLEET_SELECT`].
fn fleet_row(row: &tokio_postgres::Row) -> FleetStoreRow {
    FleetStoreRow {
        store_id: row.get(0),
        name: row.get(1),
        status: row.get(2),
        last_seen_at_ms: row.get(3),
        last_config_pull_at_ms: row.get(4),
        config_version_held: row.get(5),
        config_version_published: row.get(6),
        relay_backlog: row.get(7),
        oldest_pending_at_ms: row.get(8),
        installed_version: row.get(9),
        self_test_ok: row.get(10),
        reported_at_ms: row.get(11),
        outbox_depth: row.get(12),
        outbox_reported_at_ms: row.get(13),
        lease_generation_held: row.get(14),
        lease_reported_at_ms: row.get(15),
        lease_generation_authoritative: row.get(16),
        edge_placement: row.get(17),
        superseded_generation: row.get(18),
        retired_at: row.get(19),
        retired_by: row.get(20),
        // The region rides the same `LEFT JOIN store_lease` the placement above does, so it costs
        // no extra round trip and no per-row work (ADR-0114).
        region_country: row.get(21),
        region_label: row.get(22),
        print_agents: row.get(23),
        print_agents_reported_at_ms: row.get(24),
        package_version_id: row.get(25),
        package_refused_config_version_id: row.get(26),
        package_refused_version_id: row.get(27),
        package_refusal_reason: row.get(28),
        package_reported_at_ms: row.get(29),
        config_delivery: row.get(30),
        config_wake_samples: row.get(31),
        config_wake_p95_ms: row.get(32),
        config_wake_max_ms: row.get(33),
        config_wake_reported_at_ms: row.get(34),
        device_reads_json: row.get(35),
        device_reads_reported_at_ms: row.get(36),
        disk_free_bytes: row.get(37),
        disk_total_bytes: row.get(38),
        disk_reported_at_ms: row.get(39),
        country_report_json: row.get(40),
    }
}
