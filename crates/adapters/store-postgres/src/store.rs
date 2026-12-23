// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! [`PostgresStore`]: the pool, the migration, and the `EventStore` implementation.

use std::num::NonZeroU32;

use deadpool_postgres::{Manager, Object, Pool, PoolError};
use tokio_postgres::NoTls;
use tokio_postgres::error::SqlState;

use pos_ports::event_store::{
    AppendOutcome, ChainAnchor, EventQuery, EventStore, OutboxPosition, OutboxRecord,
};
use pos_ports::{PortError, PortName, Transactional};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::EventType;

use crate::tx::{PgTx, manager_config};
use pos_proto::ids::{EventId, StoreId, TenantId};

/// One migration as `(file stem, SQL)`, its SQL read from `migrations/<stem>.sql` at build time.
macro_rules! migration {
    ($stem:literal) => {
        (
            $stem,
            include_str!(concat!("../migrations/", $stem, ".sql")),
        )
    };
}

/// The cloud schema, in order, each migration as `(file stem, SQL)`, applied idempotently at
/// start-up ([ADR-0017](../../../../docs/adr/0017-migrations.md)). A new migration is one line at
/// the end; `migration_wiring_tests` holds this list to the files in `migrations/`.
const MIGRATIONS: &[(&str, &str)] = &[
    // The cloud schema, applied idempotently at start-up ([ADR-0017](../../../../docs/adr/0017-migrations.md)).
    migration!("0001_cloud_events"),
    // The rollup read model and the API-key table (P7), applied after 0001 and on the same idempotent
    // terms.
    migration!("0002_cloud_rollups_apikeys"),
    // The super-admin credential and session schema ([ADR-0034](../../../../docs/adr/0034-super-admin-auth.md)).
    migration!("0003_cloud_admin"),
    // The four-level configuration-tree schema ([ADR-0033](../../../../docs/adr/0033-config-tree.md)).
    migration!("0004_cloud_config_trees"),
    // The subject store: where personal data lives and is masked ([ADR-0035](../../../../docs/adr/0035-retention-and-pii-masking.md)).
    migration!("0005_cloud_subjects"),
    // The webhook-endpoint table ([ADR-0032](../../../../docs/adr/0032-webhooks.md)).
    migration!("0006_cloud_webhooks"),
    // The device-proposal table ([ADR-0041](../../../../docs/adr/0041-device-onboarding.md)).
    migration!("0007_cloud_device_proposals"),
    // The translation-grid table ([ADR-0043](../../../../docs/adr/0043-translation-grid.md)).
    migration!("0008_cloud_translations"),
    // The activation-code and device-credential tables ([ADR-0050](../../../../docs/adr/0050-activation-code-exchange.md)).
    migration!("0009_cloud_activation"),
    // The cloud order-queue table (P7).
    migration!("0010_cloud_order_queue"),
    // The cloud org registry — named Tenant/Brand/Store/Device ([ADR-0065](../../../../docs/adr/0065-cloud-org-registry.md)).
    migration!("0011_cloud_registry"),
    // The catalog authoring model (Phase 2a, ADR-0066).
    migration!("0012_cloud_catalog"),
    // Tax classes for the catalog (Phase 2a, ADR-0066 entity 10).
    migration!("0013_catalog_tax_classes"),
    // The operational item taxonomy — categories and sub-categories (Phase 2a, ADR-0066 entities 2/3).
    migration!("0014_catalog_item_taxonomy"),
    // The presentation tier — display taxonomy and per-channel layout buttons (Phase 2a, ADR-0066 11/12).
    migration!("0015_catalog_display_layout"),
    // Modifier groups (Phase 2a, ADR-0066 entities 4/5).
    migration!("0016_catalog_modifier_groups"),
    // Menu sections (Phase 2a, ADR-0066 entity 7).
    migration!("0017_catalog_menu_sections"),
    // Multi-admin console identities with roles ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md)).
    migration!("0018_cloud_admin_users"),
    // Sliding idle TTL + absolute cap on admin sessions ([ADR-0067](../../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
    migration!("0019_admin_session_sliding"),
    // Fleet liveness read model — last-seen + config-version-held per store ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md)).
    migration!("0020_store_liveness"),
    // Background-task health — last-tick per loop ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md) slice 4).
    migration!("0021_task_health"),
    // The console audit trail — append-only record of who changed what ([ADR-0069](../../../../docs/adr/0069-audit-trail.md)).
    migration!("0022_audit_log"),
    // People & access, foundation — the `employees` table ([ADR-0070](../../../../docs/adr/0070-people-and-access.md)).
    migration!("0023_employees"),
    // People & access — `role_templates` + `employee_store_assignments` ([ADR-0070](../../../../docs/adr/0070-people-and-access.md)).
    migration!("0024_role_templates_and_assignments"),
    // Floor master data — `floor_areas` + `floor_tables` ([ADR-0072](../../../../docs/adr/0072-floor-and-kitchen.md)).
    migration!("0025_floor_areas_and_tables"),
    // Kitchen master data — `kitchen_stations` + `station_routing_rules` ([ADR-0072](../../../../docs/adr/0072-floor-and-kitchen.md)).
    migration!("0026_kitchen_stations_and_routing"),
    // Operational alerts ([ADR-0073](../../../../docs/adr/0073-alerting.md), Track O2).
    migration!("0027_alerts"),
    // The per-(tax class × channel) tax rate table ([ADR-0074](../../../../docs/adr/0074-localization-and-tax.md), Track M4).
    migration!("0028_catalog_tax_rates"),
    // Per-locale item names on `catalog_items` ([ADR-0074](../../../../docs/adr/0074-localization-and-tax.md), Track M4).
    migration!("0029_catalog_item_name_translations"),
    // Media renditions in Postgres `bytea` ([ADR-0075](../../../../docs/adr/0075-media-and-file-rail.md), Track M5).
    migration!("0030_media_assets"),
    // An image reference on a catalog item ([ADR-0075](../../../../docs/adr/0075-media-and-file-rail.md), Track M5).
    migration!("0031_catalog_item_image_ref"),
    // The campaign authoring table ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    migration!("0032_campaigns"),
    // Voucher instances minted for a voucher-kind campaign ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    migration!("0033_vouchers"),
    // Scheduled, effective-dated config publishes ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    migration!("0034_scheduled_publishes"),
    // OTA report columns on the liveness read model ([ADR-0078](../../../../docs/adr/0078-sync-and-ota-closure.md), Track O3).
    migration!("0035_ota_report"),
    // Reconciliation run history ([ADR-0078](../../../../docs/adr/0078-sync-and-ota-closure.md), Track O3).
    migration!("0036_reconcile_runs"),
    // Inventory authoring: ingredients, recipes, suppliers ([ADR-0079](../../../../docs/adr/0079-inventory-and-suppliers.md), Track M6).
    migration!("0037_inventory"),
    // The OTA release registry ([ADR-0088](../../../../docs/adr/0088-ota-artifact-hosting.md), roadmap-v3 slice R2).
    migration!("0038_ota_releases"),
    // A version row per tenant for the tax-rate table ([ADR-0095](../../../../docs/adr/0095-conditional-writes-for-collections.md), Q3c slice 5b).
    migration!("0039_tax_rate_versions"),
    // An index serving the voucher list's own sort order, so a page of it is cheap
    // ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md), F2 item B3 slice 1).
    migration!("0040_voucher_page_index"),
    // An index covering the media library's total order, so a page of it is correct as well as cheap
    // ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md) decision 9, F2 item B3 slice 2).
    migration!("0041_media_page_index"),
    // An index covering the audit trail's whole order, including the `id` tiebreaker its read already
    // asks for, so a page and its total are both index-only
    // ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md) decision 9, F2 item B3 slice 2).
    migration!("0042_audit_page_index"),
    // An index covering the item master's total order, so a page of it is correct as well as cheap
    // ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md) decision 9, F2 item B3 slice 2).
    migration!("0043_catalog_item_page_index"),
    // An index covering the item master's name order, the second order the paged read offers
    // ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md), F2 item B3 slice 3).
    migration!("0044_catalog_item_name_index"),
    // An index covering the employee roster's order, so a page of it stops the scan rather than
    // truncating a completed sort ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md)).
    migration!("0045_employee_page_index"),
    // An index covering the roster's *name* order, the second order the paged read offers
    // ([ADR-0098](../../../../docs/adr/0098-paged-admin-reads.md)).
    migration!("0046_employee_name_index"),
    // Binds a store's API key to that store, so a sibling store's key can no longer read its
    // `permissions` node (production-readiness S1). Nullable: NULL stays a tenant-wide key.
    migration!("0047_api_key_store_scope"),
    // Lets approval record a device's connection and the station it serves — the two facts discovery
    // cannot find out and printing cannot do without (ADR-0100).
    migration!("0048_device_approval_facts"),
    // The store's own publish backlog on the fleet read model (production-readiness **O6**):
    // `EventStore::outbox_depth` had no production caller, so a store falling behind on its event
    // publish was invisible to everyone.
    migration!("0049_store_outbox_depth"),
    // How a rate is broken out on the invoice (ADR-0104, ADR-0105): India's CGST and SGST as separate
    // lines, because the halves go to different governments. `countries/in` publishes the breakdown as
    // a default and the console could not edit it.
    migration!("0050_tax_rate_components"),
    // The store's authoritative lease generation, and the one each box reports holding (ADR-0108,
    // production-readiness **R4**): `lease_standing` had no arguments anywhere in the tree, so a box a
    // replacement had taken over went on installing updates as though it were still the store.
    migration!("0051_store_lease"),
    // Where a store's edge runs (ADR-0110). On `store_lease` rather than on `stores`, because the
    // bump is the only write that table has, which makes "no other way to write it" structural instead
    // of a rule somebody has to keep.
    migration!("0052_edge_placement"),
    migration!("0053_superseded_generation"),
    migration!("0054_lease_retired"),
    migration!("0055_device_connection_spelling"),
    migration!("0056_device_agent"),
    // Print-agent standings on the liveness read model ([ADR-0112](../../../../docs/adr/0112-print-agents.md)).
    migration!("0057_print_agent_standings"),
    // Where in the world a hosted edge placement's machine is
    // ([ADR-0114](../../../../docs/adr/0114-region-is-required-recorded-visible.md)). On `store_lease`
    // beside the placement it qualifies, for the reason 0052 put the placement there: that table's
    // only write is the bump, so a region cannot drift from the placement it describes.
    migration!("0058_edge_placement_region"),
    // A person's answer to the region warning
    // ([ADR-0114](../../../../docs/adr/0114-region-is-required-recorded-visible.md)). One row per store
    // carrying the two country codes that were being compared, so an answer stops counting the moment
    // either of them moves — a reason written about one difference must not silence a different one.
    migration!("0059_store_region_acknowledgement"),
    // A tenant's managed reason codes
    // ([ADR-0115](../../../../docs/adr/0115-reason-codes-are-a-managed-list.md), roadmap B2.2). The list
    // `docs/pos-spec.md` §11 item 2 requires and eleven event fields cite. An entry is *retired*
    // (`active: false`) rather than deleted once anything may have cited it, so a historic void stays
    // resolvable.
    migration!("0060_reason_codes"),
    // Store groups and the batches published to them
    // ([ADR-0122](../../../../docs/adr/0122-a-store-group-is-a-delivery-cohort.md)). The cohort an
    // operator publishes to, and one durable row per `(batch, store)` saying what the publish did
    // there — `applied`, `skipped`, or `failed`. Not a fifth config layer: a batch writes the same
    // document into *N* per-store trees, so composition and the sync hot path are untouched.
    migration!("0061_store_groups"),
    // The per-store archive key and the index of what each store has shipped
    // ([ADR-0124](../../../../docs/adr/0124-a-store-that-can-be-restored.md)). The key is **wrapped**
    // under the box's `archive_key_secret` rather than stored as itself: `deploy/backup.sh` ships a
    // `pg_dump` of this database to the same off-box tier the archives sync to, so a plaintext column
    // would carry the key to the same place as the ciphertext it opens (Amendment 1).
    migration!("0062_store_archives"),
    migration!("0063_store_archive_expiry"),
    // Releases: one decision, many writes
    // ([ADR-0125](../../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)). The table holds the
    // identity and the roll-up; the writes themselves stay `scheduled_publishes` rows, which gain a
    // nullable `release_id` so ADR-0077's per-store schedule keeps working unchanged.
    migration!("0064_releases"),
    // The ceiling a role may discount up to. `billing.discount.apply` has named "the role's configured
    // ceiling" since the permission catalogue was written and there was nowhere to configure one, so
    // the edge's safe reading — an absent ceiling is zero, and every discount needs a manager — was the
    // only reading available. This column is what lets a tenant say otherwise.
    migration!("0065_role_discount_ceiling"),
    // The course entity every `course_id` in the tree already pointed at, and the column that lets an
    // item declare which course it is on
    // ([ADR-0130](../../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
    migration!("0066_catalog_courses"),
    // The chain heads a store publishes, and the contradictions among them
    // ([ADR-0131](../../../../docs/adr/0131-a-chained-event-log.md) decision 4). The primary key on
    // `(tenant_id, store_id, chain_seq)` is the refusal: one head per chain length, for ever.
    migration!("0067_chain_anchors"),
    // The clock a scheduled publish was timed against
    // ([ADR-0125](../../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §26). The instant was
    // already written per store; the zone it was read in was not, so the console could print the moment
    // but not the sentence an operator approved.
    migration!("0068_scheduled_publish_timezone"),
    // The claims a box installed with no store opens, and a console user binds to a device slot
    // ([ADR-0148](../../../../docs/adr/0148-an-unclaimed-box-shows-a-code-and-the-console-claims-it.md)).
    migration!("0069_device_claims"),
    // A tenant's vendor connections, their secrets sealed before they arrive
    // ([ADR-0153](../../../../docs/adr/0153-a-vendor-is-a-provider-the-cloud-chooses.md)).
    migration!("0070_integration_connections"),
    // Whether a cash drawer is wired to a printer, which the console marks and the edge reads before it
    // opens one ([ADR-0165](../../../../docs/adr/0165-cash-paid-in-and-out-is-counted-in-the-drawer-and-a-no-sale-opening-needs-a-manager.md)).
    migration!("0071_device_drawer"),
    // The values a tenant writes for its settings, at tenant, brand, store-group or store scope
    // ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)).
    migration!("0072_setting_values"),
    // Every role that exists gains the seven till permissions ADR-0158 named, once, behind a marker in
    // `data_migrations` so a later boot does not hand back one an owner removed
    // ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)).
    migration!("0073_roles_keep_every_till_action"),
    // A role grants each permission directly or with approval, and every role that exists is given,
    // once, each PIN-flagged permission it does not grant directly, with approval
    // ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 4).
    migration!("0074_role_permissions_with_approval"),
    // The fee rules a tenant writes, at tenant, brand or store scope, merged by fee id down the tree
    // ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md)).
    migration!("0075_fee_rules"),
    // Every role that exists is given, once, `billing.fee.waive` on the terms it grants
    // `billing.discount.override_ceiling`: directly where it grants that directly, and with approval
    // otherwise ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md) decision 5).
    migration!("0076_roles_can_waive_a_fee"),
    // An assignment reaches a store group or every store of the tenant, beside the one-store rows
    // ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 3).
    migration!("0077_employee_scope_assignments"),
    // What paper a printer takes and whether it cuts it, which the console sets and the edge lays a
    // receipt out for ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    // decision 2).
    migration!("0078_device_paper"),
    // Every role that exists, closes a shift directly and grants a PIN-flagged permission directly is
    // given, once, `reports.takings.view`, and no other role is: the approvers who close shifts, as a new
    // tenant's are ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    // decision 2).
    migration!("0079_approvers_who_close_a_shift_see_takings"),
    // How long a kitchen station's tickets wait before its display marks them late, which the console
    // sets per station ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    // decision 2).
    migration!("0080_station_late_after"),
    // The language a kitchen station's tickets print in, which the console sets per station
    // ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    // decision 2).
    migration!("0081_station_ticket_language"),
    // A till's own receipt printer and receipt languages, which the console sets per terminal
    // ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    // decision 4).
    migration!("0082_terminal_receipts"),
    // The stores whose people the cloud publishes again by itself after a migration changes what
    // their roles grant, and, once, every store whose people have been published
    // ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)). A later
    // migration that changes what roles grant queues its stores here too: the file's header states how.
    migration!("0083_people_republishes"),
    // Every role that exists is given, once, `cash.shift.manage_other_till` on the terms it grants
    // `cash.drawer.open_no_sale`: directly where it grants that directly, and with approval otherwise,
    // and every store whose people have been published is queued for the cloud to publish them again
    // ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decision 3).
    migration!("0084_roles_can_manage_another_tills_drawer"),
    // A till's own default float, which the console sets per terminal
    // ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decision 4).
    migration!("0085_terminal_opening_float"),
    // Every role that exists is given, once, `cash.drawer.override_assignment` on the terms it grants
    // `cash.drawer.open_no_sale`, as 0084 gave `cash.shift.manage_other_till`, and every store whose
    // people have been published is queued for the cloud to publish them again
    // ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decision 9).
    migration!("0086_roles_can_override_an_assigned_drawer"),
    // Every role that exists is given, once, `billing.bill.void_settled` on the terms it grants
    // `billing.bill.void`, and every store whose people have been published is queued for the cloud to
    // publish them again
    // ([ADR-0184](../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md) decision 4).
    migration!("0087_roles_can_void_a_paid_bill"),
    // Every role that exists and grants `admin.config.edit` directly is given, once,
    // `reports.shift.read_x` directly, and every store whose people have been published is queued for
    // the cloud to publish them again
    // ([ADR-0187](../../../docs/adr/0187-a-shift-is-handed-over-at-the-till-and-read-there.md) decision 4).
    migration!("0088_roles_can_read_a_shifts_x"),
    migration!("0089_packages"),
    migration!("0090_store_liveness_package"),
    migration!("0091_store_liveness_config_wake"),
    migration!("0092_custom_values"),
    migration!("0093_custom_subjects"),
    migration!("0094_store_liveness_device_reads"),
    migration!("0095_terminal_device_class"),
    migration!("0096_floor_area_parent"),
    migration!("0097_webhook_event_types"),
    migration!("0098_gateway_endpoints"),
    migration!("0099_gateway_calls"),
    migration!("0100_tenant_keys"),
    migration!("0101_subject_store_and_expiry"),
    migration!("0102_order_queue_by_store_order"),
    migration!("0103_catalog_item_codes"),
    migration!("0104_roles_can_leave_a_kiosk"),
    migration!("0105_einvoice_symbols"),
    migration!("0106_einvoice_submissions"),
    migration!("0107_einvoice_numbers_unique"),
    migration!("0108_einvoice_submissions_by_bill"),
    migration!("0109_einvoice_correction_requests"),
    migration!("0110_integration_runs"),
    migration!("0111_store_liveness_disk"),
    migration!("0112_store_lan_ca"),
    migration!("0113_store_liveness_store_lan"),
    migration!("0114_catalog_display_category_parent"),
    migration!("0115_api_key_partner"),
    // Option groups carry their rules on the link ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).
    migration!("0116_catalog_option_groups"),
    // A channel's prices derive from one base ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)).
    migration!("0117_catalog_menu_price_rules"),
    // A placement's availability windows, dayparts ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md) decision 3).
    migration!("0119_catalog_placement_availability"),
];

/// How many pooled connections the cloud keeps to PostgreSQL.
const POOL_SIZE: usize = 16;

/// An `EventStore` and its onward outbox over PostgreSQL, behind a `deadpool` pool
/// ([ADR-0016](../../../../docs/adr/0016-postgres-access.md)). Cloneable and shareable: every clone
/// draws from the same pool.
#[derive(Clone, Debug)]
pub struct PostgresStore {
    pub(crate) pool: Pool,
    /// What every config-tree handle tells after a committed save, if anything.
    pub(crate) config_saved: Option<crate::config_saved::ConfigSaved>,
}

impl PostgresStore {
    /// Builds a store over a pool parsed from a libpq connection string (`postgres://…` or
    /// `host=… user=…`). No connection is opened until the first use.
    ///
    /// # Errors
    ///
    /// [`PortError::invalid_argument`] if the connection string does not parse, or
    /// [`PortError::internal`] if the pool cannot be built.
    pub fn connect(database_url: &str) -> Result<Self, PortError> {
        let config: tokio_postgres::Config = database_url.parse().map_err(|error| {
            PortError::invalid_argument(PortName::EventStore, "invalid database connection string")
                .with_source(error)
        })?;
        let manager = Manager::from_config(config, NoTls, manager_config());
        let pool = Pool::builder(manager)
            .max_size(POOL_SIZE)
            .build()
            .map_err(|error| {
                PortError::internal(PortName::EventStore, "could not build the connection pool")
                    .with_source(error)
            })?;
        Ok(Self {
            pool,
            config_saved: None,
        })
    }

    /// Applies the cloud schema, idempotently — safe to run on every boot.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or a statement fails.
    pub async fn migrate(&self) -> Result<(), PortError> {
        let connection = self.connection().await?;
        for (_stem, sql) in MIGRATIONS {
            connection.batch_execute(sql).await.map_err(unavailable)?;
        }
        Ok(())
    }

    /// The materialised-rollup store over this pool ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `RollupStore` seam over it.
    #[must_use]
    pub fn rollups(&self) -> crate::rollups::PostgresRollups {
        crate::rollups::PostgresRollups::new(self.pool.clone())
    }

    /// The custom-value projection over this pool (ADR-0194); `pos-cloud-reports` implements its
    /// `CustomValueStore` seam over it.
    #[must_use]
    pub fn custom_values(&self) -> crate::custom_values::PostgresCustomValues {
        crate::custom_values::PostgresCustomValues::new(self.pool.clone())
    }

    /// The store-archive registry over this pool
    /// ([ADR-0124](../../../../docs/adr/0124-a-store-that-can-be-restored.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ArchiveStore` seam over
    /// it. The key it moves is **wrapped** — this crate holds no secret that could open one.
    #[must_use]
    pub fn archives(&self) -> crate::archives::PostgresArchives {
        crate::archives::PostgresArchives::new(self.pool.clone())
    }

    /// The API-key store over this pool ([ADR-0037](../../../../docs/adr/0037-api-keys.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ApiKeyStore` seam over it.
    #[must_use]
    pub fn api_keys(&self) -> crate::apikeys::PostgresApiKeys {
        crate::apikeys::PostgresApiKeys::new(self.pool.clone())
    }

    /// The activation-code store over this pool ([ADR-0050](../../../../docs/adr/0050-activation-code-exchange.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ActivationCodeStore` seam
    /// over it.
    #[must_use]
    pub fn activation_codes(&self) -> crate::activation::PostgresActivationCodes {
        crate::activation::PostgresActivationCodes::new(self.pool.clone())
    }

    /// The device-claim store over this pool
    /// ([ADR-0148](../../../../docs/adr/0148-an-unclaimed-box-shows-a-code-and-the-console-claims-it.md)).
    #[must_use]
    pub fn claims(&self) -> crate::claims::PostgresClaims {
        crate::claims::PostgresClaims::new(self.pool.clone())
    }

    /// The super-admin credential and session store over this pool ([ADR-0034](../../../../docs/adr/0034-super-admin-auth.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `AdminStore` seam over it.
    #[must_use]
    pub fn admin(&self) -> crate::admin::PostgresAdmin {
        crate::admin::PostgresAdmin::new(self.pool.clone())
    }

    /// The subject store over this pool ([ADR-0035](../../../../docs/adr/0035-retention-and-pii-masking.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `SubjectStore` seam over it.
    #[must_use]
    pub fn subjects(&self) -> crate::subjects::PostgresSubjects {
        crate::subjects::PostgresSubjects::new(self.pool.clone())
    }

    /// The webhook-endpoint store over this pool ([ADR-0032](../../../../docs/adr/0032-webhooks.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `WebhookEndpointStore` seam
    /// over it.
    #[must_use]
    pub fn webhooks(&self) -> crate::webhooks::PostgresWebhooks {
        crate::webhooks::PostgresWebhooks::new(self.pool.clone())
    }

    /// The order-queue store over this pool (P7).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `OrderQueueStore` seam over
    /// it.
    #[must_use]
    pub fn order_queue(&self) -> crate::order_queue::PostgresOrderQueue {
        crate::order_queue::PostgresOrderQueue::new(self.pool.clone())
    }

    /// The store→tenant directory over this pool (P7).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `StoreDirectory` seam over it.
    #[must_use]
    pub fn store_directory(&self) -> crate::order_queue::PostgresStoreDirectory {
        crate::order_queue::PostgresStoreDirectory::new(self.pool.clone())
    }

    /// The reconciliation query over this pool ([ADR-0040](../../../../docs/adr/0040-reconciliation.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ReconcileStore` seam over it.
    #[must_use]
    pub fn reconcile(&self) -> crate::reconcile::PostgresReconcile {
        crate::reconcile::PostgresReconcile::new(self.pool.clone())
    }

    /// The chain-anchor ledger over this pool ([ADR-0131](../../../../docs/adr/0131-a-chained-event-log.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `AnchorLedger` seam over it.
    #[must_use]
    pub fn chain_anchors(&self) -> crate::anchors::PostgresAnchors {
        crate::anchors::PostgresAnchors::new(self.pool.clone())
    }

    /// The OTA release registry over this pool ([ADR-0088](../../../../docs/adr/0088-ota-artifact-hosting.md), roadmap-v3 slice R2).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ArtifactStore` seam over it.
    #[must_use]
    pub fn ota_artifacts(&self) -> crate::ota::PostgresArtifacts {
        crate::ota::PostgresArtifacts::new(self.pool.clone())
    }

    /// The device-proposal store over this pool ([ADR-0041](../../../../docs/adr/0041-device-onboarding.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `DeviceProposalStore` seam
    /// over it.
    #[must_use]
    pub fn device_proposals(&self) -> crate::devices::PostgresDeviceProposals {
        crate::devices::PostgresDeviceProposals::new(self.pool.clone())
    }

    /// The translation-grid store over this pool ([ADR-0043](../../../../docs/adr/0043-translation-grid.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `TranslationStore` seam over
    /// it.
    #[must_use]
    pub fn translations(&self) -> crate::translations::PostgresTranslations {
        crate::translations::PostgresTranslations::new(self.pool.clone())
    }

    /// The org-registry store over this pool ([ADR-0065](../../../../docs/adr/0065-cloud-org-registry.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `RegistryStore` seam over it.
    #[must_use]
    pub fn registry(&self) -> crate::registry::PostgresRegistry {
        crate::registry::PostgresRegistry::new(self.pool.clone())
    }

    /// The fleet read model over this pool ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `FleetStore` seam over it. A
    /// read-only join across `stores`, `store_liveness`, `config_trees`, and `order_queue`.
    #[must_use]
    pub fn fleet(&self) -> crate::fleet::PostgresFleet {
        crate::fleet::PostgresFleet::new(self.pool.clone())
    }

    /// The background-task health store over this pool ([ADR-0068](../../../../docs/adr/0068-fleet-liveness.md) slice 4).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `TaskHealthStore` seam over
    /// it. Each background loop records its tick here; the `/admin` health route reads it.
    #[must_use]
    pub fn task_health(&self) -> crate::task_health::PostgresTaskHealth {
        crate::task_health::PostgresTaskHealth::new(self.pool.clone())
    }

    /// The console audit trail over this pool ([ADR-0069](../../../../docs/adr/0069-audit-trail.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `AuditStore` seam over it. An
    /// append-only record of who changed what across the `/admin` write routes.
    #[must_use]
    pub fn audit(&self) -> crate::audit::PostgresAudit {
        crate::audit::PostgresAudit::new(self.pool.clone())
    }

    /// The operational-alert store over this pool ([ADR-0073](../../../../docs/adr/0073-alerting.md), Track O2).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `AlertStore` seam over it. The
    /// alert evaluator opens/refreshes/resolves alerts here; the `/admin` alerts route reads them.
    #[must_use]
    pub fn alerts(&self) -> crate::alerts::PostgresAlerts {
        crate::alerts::PostgresAlerts::new(self.pool.clone())
    }

    /// The employee store over this pool (Track M1, [ADR-0070](../../../../docs/adr/0070-people-and-access.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `EmployeeStore` seam over it.
    /// Tenant-scoped, RLS-isolated; the PIN is held only as its Argon2id hash and never read out.
    #[must_use]
    pub fn people(&self) -> crate::people::PostgresPeople {
        crate::people::PostgresPeople::new(self.pool.clone())
    }

    /// The floor master-data store over this pool (Track M2, [ADR-0072](../../../../docs/adr/0072-floor-and-kitchen.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `AreaStore`/`TableStore` seams
    /// over it. Tenant-scoped and per-store; areas and tables are archived, never deleted.
    #[must_use]
    pub fn floor(&self) -> crate::floor::PostgresFloor {
        crate::floor::PostgresFloor::new(self.pool.clone())
    }

    /// The catalog authoring store over this pool (Phase 2a, [ADR-0066](../../../../docs/adr/0066-cloud-catalog.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `CatalogStore` seam over it and
    /// compiles the authored model into a `MenuBook`.
    #[must_use]
    pub fn catalog(&self) -> crate::catalog::PostgresCatalog {
        crate::catalog::PostgresCatalog::new(self.pool.clone())
    }

    /// The per-(tax class × channel) tax-rate store over this pool ([ADR-0074](../../../../docs/adr/0074-localization-and-tax.md), Track M4).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `TaxRateStore` seam over it.
    #[must_use]
    pub fn tax_rates(&self) -> crate::tax_rates::PostgresTaxRates {
        crate::tax_rates::PostgresTaxRates::new(self.pool.clone())
    }

    /// The media-rendition store over this pool ([ADR-0075](../../../../docs/adr/0075-media-and-file-rail.md), Track M5).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `MediaStore` seam over it.
    #[must_use]
    pub fn media(&self) -> crate::media::PostgresMedia {
        crate::media::PostgresMedia::new(self.pool.clone())
    }

    /// The campaign authoring store over this pool ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `CampaignStore` seam over it.
    #[must_use]
    pub fn campaigns(&self) -> crate::campaigns::PostgresCampaigns {
        crate::campaigns::PostgresCampaigns::new(self.pool.clone())
    }

    /// The inventory authoring store over this pool ([ADR-0079](../../../../docs/adr/0079-inventory-and-suppliers.md), Track M6).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `InventoryStore` seam over it.
    #[must_use]
    pub fn inventory(&self) -> crate::inventory::PostgresInventory {
        crate::inventory::PostgresInventory::new(self.pool.clone())
    }

    /// A tenant's vendor connections over this pool
    /// ([ADR-0153](../../../../docs/adr/0153-a-vendor-is-a-provider-the-cloud-chooses.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ConnectionStore` seam over
    /// it, and seals every secret before a document reaches it.
    #[must_use]
    pub fn connections(&self) -> crate::connections::PostgresConnections {
        crate::connections::PostgresConnections::new(self.pool.clone())
    }

    /// A tenant's setting values over this pool
    /// ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `SettingsStore` seam over it.
    #[must_use]
    pub fn settings(&self) -> crate::settings::PostgresSettings {
        crate::settings::PostgresSettings::new(self.pool.clone())
    }

    /// The package store over this pool
    /// ([ADR-0189](../../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md)).
    #[must_use]
    pub fn packages(&self) -> crate::packages::PostgresPackages {
        crate::packages::PostgresPackages::new(self.pool.clone())
    }

    /// The record of the one-time data changes the cloud has made through its own code, rather
    /// than in a migration's SQL (`data_migrations`, migration 0073).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `DataMigrations` seam over it.
    #[must_use]
    pub fn data_migrations(&self) -> crate::data_migrations::PostgresDataMigrations {
        crate::data_migrations::PostgresDataMigrations::new(self.pool.clone())
    }

    /// The stores whose people the cloud publishes again by itself (`people_republishes`,
    /// migration 0083).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `PeopleRepublishStore` seam
    /// over it, and the people republisher drains it.
    #[must_use]
    pub fn people_republishes(&self) -> crate::people_republishes::PostgresPeopleRepublishes {
        crate::people_republishes::PostgresPeopleRepublishes::new(self.pool.clone())
    }

    /// A tenant's fee rules over this pool
    /// ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `FeeRuleStore` seam over it.
    #[must_use]
    pub fn fee_rules(&self) -> crate::fee_rules::PostgresFeeRules {
        crate::fee_rules::PostgresFeeRules::new(self.pool.clone())
    }

    /// The reason-code authoring store over this pool
    /// ([ADR-0115](../../../../docs/adr/0115-reason-codes-are-a-managed-list.md), roadmap B2.2).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ReasonCodeStore` seam over it.
    #[must_use]
    pub fn reason_codes(&self) -> crate::reason_codes::PostgresReasonCodes {
        crate::reason_codes::PostgresReasonCodes::new(self.pool.clone())
    }

    /// The store-group tables over this pool
    /// ([ADR-0122](../../../../docs/adr/0122-a-store-group-is-a-delivery-cohort.md)).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `StoreGroupStore` seam over
    /// it. Four tables behind one handle because they are one subject — a cohort and what was
    /// published to it — and splitting them would make a batch's write span two adapters for no
    /// gain.
    #[must_use]
    pub fn store_groups(&self) -> crate::store_groups::PostgresStoreGroups {
        crate::store_groups::PostgresStoreGroups::new(self.pool.clone())
    }

    /// The voucher store over this pool ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `VoucherStore` seam over it.
    #[must_use]
    pub fn vouchers(&self) -> crate::vouchers::PostgresVouchers {
        crate::vouchers::PostgresVouchers::new(self.pool.clone())
    }

    /// The scheduled-publish store over this pool ([ADR-0077](../../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    ///
    /// A cheap handle sharing the same pool; `pos-cloud` implements its `ScheduledPublishStore` seam
    /// over it, and the activator loop reads its due rows.
    #[must_use]
    pub fn scheduled_publishes(&self) -> crate::scheduling::PostgresScheduledPublishes {
        crate::scheduling::PostgresScheduledPublishes::new(self.pool.clone())
    }

    /// The config-release store over this pool
    /// ([ADR-0125](../../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)).
    ///
    /// Holds the identity and the roll-up only; a release's writes are the `scheduled_publishes` rows
    /// carrying its id, read through [`Self::scheduled_publishes`].
    #[must_use]
    pub fn config_releases(&self) -> crate::config_releases::PostgresConfigReleases {
        crate::config_releases::PostgresConfigReleases::new(self.pool.clone())
    }

    /// Every `(tenant, store)` that has ever recorded an event — the fleet the rollup projector keeps
    /// current ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)).
    ///
    /// The fleet the rollup projector maintains: every **Active** store in the registry
    /// ([ADR-0065](../../../../docs/adr/0065-cloud-org-registry.md)), read as the trusted role so it
    /// spans every tenant (RLS bypassed).
    ///
    /// This reads the registry `stores` table rather than `SELECT DISTINCT … FROM events` (the O4
    /// perf-wave-2 change, [ADR-0081](../../../../docs/adr/0081-reports-and-analytics.md)): a metadata
    /// read instead of a full scan of the event log on every projector pass. A store is registered at
    /// provisioning, so a store that has emitted events is registered; an archived store drops out of
    /// the sweep (its stored rollup is left intact and still readable), and a registered store with no
    /// events simply folds nothing. A row whose ids are not ULIDs (impossible for rows this adapter
    /// wrote) is skipped rather than failing the whole listing.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn list_active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
        let connection = self.connection().await?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id FROM stores WHERE status = 'active'",
                &[],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                let tenant: String = row.get(0);
                let store: String = row.get(1);
                Some((tenant.parse().ok()?, store.parse().ok()?))
            })
            .collect())
    }

    /// Creates the monthly partition covering `business_date` (an `YYYY-MM-DD` string), ahead of
    /// need. Idempotent. The cloud scheduler calls this before a month is written to (ADR-0022).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, or [`PortError::invalid_argument`]
    /// if the date does not parse.
    pub async fn ensure_partition(&self, business_date: &str) -> Result<(), PortError> {
        let connection = self.connection().await?;
        connection
            .execute(
                "SELECT create_events_partition(to_date($1, 'YYYY-MM-DD'))",
                &[&business_date],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn connection(&self) -> Result<Object, PortError> {
        self.pool.get().await.map_err(pool_unavailable)
    }
}

impl Transactional for PostgresStore {
    type Tx = PgTx;

    async fn begin(&self) -> Result<Self::Tx, PortError> {
        // Held by the transaction before `BEGIN` is sent, so a caller cancelled while it is in
        // flight drops a `PgTx`, whose connection then closes rather than going back open.
        let tx = PgTx::new(self.connection().await?);
        tx.client()?
            .batch_execute("BEGIN")
            .await
            .map_err(unavailable)?;
        Ok(tx)
    }
}

impl EventStore for PostgresStore {
    async fn append(
        &self,
        tx: &mut Self::Tx,
        events: &[EventEnvelope<RawPayload>],
    ) -> Result<AppendOutcome, PortError> {
        let Some(first) = events.first() else {
            return Ok(AppendOutcome::default());
        };
        // A batch is one store's, so the outbox stays per-store and a mixed batch is a caller bug.
        if events.iter().any(|event| event.store_id != first.store_id) {
            return Err(PortError::invalid_argument(
                PortName::EventStore,
                "a batch must belong to a single store",
            ));
        }

        let mut outcome = AppendOutcome::default();
        for event in events {
            // Serialised to text and stored in a `json` column, which keeps the exact bytes. The
            // contract requires a replayed event to read back identical to the first writer's, so
            // this must not go through anything that normalises — see the migration's note on
            // `json` vs `jsonb`. The parameter is cast `$5::text::json` rather than `$5::json`
            // because the latter makes PostgreSQL infer the parameter itself as `json`, which the
            // text we bind cannot satisfy; the `::text` step pins the inference to `text` first.
            let envelope = serde_json::to_string(event).map_err(encode)?;
            let business_date = event.business_date.to_string();
            let event_id = event.event_id.to_string();
            let tenant_id = event.tenant_id.to_string();
            let store_id = event.store_id.to_string();

            // Idempotent by (business_date, event_id) — which is event_id in practice, since a replay
            // carries the same business_date. The stored copy wins; the incoming one is discarded.
            let inserted = tx
                .client()?
                .execute(
                    "INSERT INTO events (business_date, event_id, tenant_id, store_id, envelope) \
                     VALUES (to_date($1, 'YYYY-MM-DD'), $2, $3, $4, $5::text::json) \
                     ON CONFLICT (business_date, event_id) DO NOTHING",
                    &[&business_date, &event_id, &tenant_id, &store_id, &envelope],
                )
                .await
                .map_err(unavailable)?;

            if inserted == 1 {
                outcome.appended = outcome.appended.saturating_add(1);
                tx.client()?
                    .execute(
                        "INSERT INTO event_outbox (store_id, envelope) VALUES ($1, $2::text::json)",
                        &[&store_id, &envelope],
                    )
                    .await
                    .map_err(unavailable)?;
            } else {
                outcome.duplicates = outcome.duplicates.saturating_add(1);
            }
        }
        Ok(outcome)
    }

    async fn read(&self, query: &EventQuery) -> Result<Vec<EventEnvelope<RawPayload>>, PortError> {
        let connection = self.connection().await?;
        let store_id = query.store_id.to_string();
        let limit = i64::from(query.limit.get());
        // ULID strings sort lexicographically in event-time order, so ordering and the `after`
        // cursor are plain text comparisons.
        let rows =
            match query.after {
                Some(after) => connection
                    .query(
                        "SELECT envelope::text FROM events WHERE store_id = $1 AND event_id > $2 \
                         ORDER BY event_id ASC LIMIT $3",
                        &[&store_id, &after.to_string(), &limit],
                    )
                    .await,
                None => {
                    connection
                        .query(
                            "SELECT envelope::text FROM events WHERE store_id = $1 \
                         ORDER BY event_id ASC LIMIT $2",
                            &[&store_id, &limit],
                        )
                        .await
                }
            }
            .map_err(unavailable)?;

        let mut events = Vec::with_capacity(rows.len());
        for row in rows {
            let envelope: String = row.get(0);
            events.push(serde_json::from_str(&envelope).map_err(encode)?);
        }
        Ok(events)
    }

    /// `None`: the cloud's copy of the log is not chained (ADR-0131). The chain is a property of
    /// the *store's* own log, written by its single writer; the cloud receives events already
    /// stamped and verifies them against the anchor rather than re-deriving a chain of its own.
    async fn chain_head(&self, _store_id: StoreId) -> Result<Option<ChainAnchor>, PortError> {
        Ok(None)
    }

    async fn contains(&self, store_id: StoreId, event_id: EventId) -> Result<bool, PortError> {
        let connection = self.connection().await?;
        let row = connection
            .query_one(
                "SELECT EXISTS(SELECT 1 FROM events WHERE store_id = $1 AND event_id = $2)",
                &[&store_id.to_string(), &event_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.get(0))
    }

    async fn outbox_batch(
        &self,
        store_id: StoreId,
        after: OutboxPosition,
        limit: NonZeroU32,
    ) -> Result<Vec<OutboxRecord>, PortError> {
        let connection = self.connection().await?;
        let after = i64::try_from(after.get()).unwrap_or(i64::MAX);
        let limit = i64::from(limit.get());
        let rows = connection
            .query(
                "SELECT position, envelope::text FROM event_outbox \
                 WHERE store_id = $1 AND position > $2 ORDER BY position ASC LIMIT $3",
                &[&store_id.to_string(), &after, &limit],
            )
            .await
            .map_err(unavailable)?;

        let mut records = Vec::with_capacity(rows.len());
        for row in rows {
            let position: i64 = row.get(0);
            let envelope: String = row.get(1);
            records.push(OutboxRecord {
                position: OutboxPosition::new(u64::try_from(position).unwrap_or(0)),
                envelope: serde_json::from_str(&envelope).map_err(encode)?,
            });
        }
        Ok(records)
    }

    async fn acknowledge_outbox(
        &self,
        store_id: StoreId,
        through: OutboxPosition,
    ) -> Result<u64, PortError> {
        let connection = self.connection().await?;
        let through = i64::try_from(through.get()).unwrap_or(i64::MAX);
        connection
            .execute(
                "DELETE FROM event_outbox WHERE store_id = $1 AND position <= $2",
                &[&store_id.to_string(), &through],
            )
            .await
            .map_err(unavailable)
    }

    async fn outbox_depth(&self, store_id: StoreId) -> Result<u64, PortError> {
        let connection = self.connection().await?;
        let row = connection
            .query_one(
                "SELECT count(*) FROM event_outbox WHERE store_id = $1",
                &[&store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        let count: i64 = row.get(0);
        Ok(u64::try_from(count).unwrap_or(0))
    }

    async fn outbox_depth_of(
        &self,
        store_id: StoreId,
        event_type: EventType,
    ) -> Result<u64, PortError> {
        crate::outbox_count::depth_of(self, store_id, event_type).await
    }
}

/// What a conditional `UPDATE` did
/// ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)).
///
/// Every conditional write in this crate has the same shape:
///
/// ```sql
/// UPDATE t SET … WHERE <key> AND xmin::text = $n RETURNING xmin::text
/// ```
///
/// One statement, so the compare and the swap cannot be separated. `xmin` is the transaction that
/// last wrote the row, which Postgres changes on every `UPDATE` — no column to add, no trigger to
/// maintain, and nothing a future `UPDATE` can forget to set.
///
/// **The comparison is on `xmin::text`, not `$n::xid`.** Casting caller-supplied text to `xid`
/// raises `invalid input syntax for type xid` on anything non-numeric, which would turn a client
/// sending a stale or garbled tag into a `500` instead of the `412` it has earned. Comparing as
/// text cannot fail: a tag that is not a transaction id simply does not match. The row is already
/// located by its primary key, so the un-indexable comparison costs nothing.
///
/// Zero rows is ambiguous on its own — wrong version, or no such row — so the caller probes once,
/// on the failure path only, to tell the caller's `412` from its `404`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RowUpdate {
    /// Applied. Carries the row's new version.
    Updated(String),
    /// The row is there, at a different version.
    VersionMismatch,
    /// No such row.
    NotFound,
}

/// Maps a database error to the port's unavailable status.
pub(crate) fn unavailable(error: tokio_postgres::Error) -> PortError {
    PortError::unavailable(PortName::EventStore, "the cloud database failed").with_source(error)
}

/// Maps a failed insert whose one refusal is a unique index: a unique violation (SQLSTATE `23505`)
/// is the row being there already, [`PortError::already_exists`] with `message`, and every other
/// failure is the database's, as [`unavailable`] maps it.
///
/// A conflict is not an outage. Reported as `unavailable`, it told the console the service was down
/// and invited a retry that can never succeed.
///
/// The duplicate carries `message` alone, not the database's error beneath it: that error quotes the
/// key's values, a key can be what identifies a person — a staff code is one — and `message` already
/// says everything the caller acts on.
pub(crate) fn already_exists_or_unavailable(
    error: tokio_postgres::Error,
    message: &'static str,
) -> PortError {
    if error.code() == Some(&SqlState::UNIQUE_VIOLATION) {
        PortError::already_exists(PortName::EventStore, message)
    } else {
        unavailable(error)
    }
}

/// Maps a pool checkout failure (no connection available) to the port's unavailable status.
pub(crate) fn pool_unavailable(error: PoolError) -> PortError {
    PortError::unavailable(PortName::EventStore, "the cloud database is unavailable")
        .with_source(error)
}

/// Maps an envelope (de)serialisation failure to the port's internal status.
fn encode(error: serde_json::Error) -> PortError {
    PortError::internal(
        PortName::EventStore,
        "could not (de)serialise an event envelope",
    )
    .with_source(error)
}

/// The `total` behind a paged read: the window count the returned rows carry, or a second count
/// when the window returned none.
///
/// `count(*) OVER()` rides on the page's own `SELECT`, so every returned row carries the same total,
/// it costs no extra round trip, and it is read from the same snapshot as the page — the count
/// cannot disagree with the rows it labels. That is why all five paged reads use it.
///
/// But a window with no rows produces no output row at all, so there is nowhere for the count to
/// ride. Reading that absence as `total = 0` is a *wrong* answer, not a missing one: a pager sitting
/// one page past the end of a set is told the set is empty, so it renders "no results" and offers no
/// page to go back to. The set is not empty; the caller just asked past its end.
///
/// So an empty window, and only an empty window, pays for a second query. `count_sql` must carry the
/// same predicate as the page's `SELECT` — every caller builds both from the same filter constant,
/// so the two cannot drift apart. Being a second statement it is a second snapshot, which is the
/// usual reason to avoid it; here it is harmless, because there are no rows for the count to
/// disagree with.
///
/// **The count is read from the end, not from a counted index.** This took a `count_column` argument
/// once, and every caller passed a number it had counted by hand against a `*_COLUMNS` constant
/// defined somewhere else in the crate. Adding a column to one of those constants silently moved the
/// count one place right, and the paged read then asked PostgreSQL for a `text` column as an `i64` —
/// which compiles, passes every fake, and fails on the first real connection. `count(*) OVER()` is
/// appended by the caller, so it is the last column of the window by construction; reading it from
/// there makes the whole class of mistake unrepresentable rather than merely fixed.
pub(crate) async fn window_total(
    connection: &Object,
    rows: &[tokio_postgres::Row],
    count_sql: &str,
    count_params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> Result<i64, PortError> {
    // A window row always has at least the count in it, so the `columns > 0` guard cannot fail. It
    // is a guard rather than a subtraction because the alternative is an underflow, and falling
    // through to the count query is the right answer for a row that somehow carried nothing.
    match rows.first().map(|row| (row, row.len())) {
        Some((row, columns)) if columns > 0 => Ok(row.get::<_, i64>(columns - 1)),
        _ => Ok(connection
            .query_one(count_sql, count_params)
            .await
            .map_err(unavailable)?
            .get(0)),
    }
}

#[cfg(test)]
mod migration_wiring_tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use super::MIGRATIONS;

    /// Every `.sql` file in the migrations directory, by stem, in name order.
    fn migration_stems() -> BTreeSet<String> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        fs::read_dir(&dir)
            .expect("the migrations directory is beside this crate")
            .map(|entry| entry.expect("a readable directory entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .map(|path| {
                path.file_stem()
                    .expect("a .sql file has a stem")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    /// A migration file nothing runs is not a migration; it is a document.
    ///
    /// This has already happened once — 0013 to 0017 sat in the directory unwired, so five tables
    /// the code queried did not exist on a fresh database and the failure surfaced as a runtime
    /// query error rather than as anything a build could see. So the runner's list must be exactly
    /// the directory: every file once, nothing that is not a file.
    #[test]
    fn every_migration_file_is_applied_exactly_once() {
        let listed: Vec<&str> = MIGRATIONS.iter().map(|(stem, _sql)| *stem).collect();
        let unique: BTreeSet<&str> = listed.iter().copied().collect();
        assert_eq!(unique.len(), listed.len(), "a migration is listed twice");
        let files = migration_stems();
        let missing: Vec<&String> = files
            .iter()
            .filter(|stem| !unique.contains(stem.as_str()))
            .collect();
        let extra: Vec<&&str> = unique
            .iter()
            .filter(|stem| !files.contains(**stem))
            .collect();
        assert!(
            missing.is_empty(),
            "migrations exist that no boot applies: {missing:?}"
        );
        assert!(
            extra.is_empty(),
            "listed migrations with no file: {extra:?}"
        );
    }

    /// The runner is ordered, and the order is the numbering: 0052 alters a table 0051 created. A
    /// file applied out of order would run against a schema that does not yet have what it alters —
    /// on a *fresh* database only, which is the worst place to find it, because every database that
    /// already exists would keep working.
    #[test]
    fn the_runner_applies_migrations_in_numeric_order() {
        let listed: Vec<&str> = MIGRATIONS.iter().map(|(stem, _sql)| *stem).collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        assert_eq!(listed, sorted, "the list is not in numeric order");
    }
}
