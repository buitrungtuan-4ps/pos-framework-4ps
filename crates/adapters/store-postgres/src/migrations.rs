// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud schema's migrations, in order, which [`crate::PostgresStore`] applies at start-up.
//! Their own module so the list grows here rather than inside the store (ADR-0170 decision 3).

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
pub(crate) const MIGRATIONS: &[(&str, &str)] = &[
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
    // Scoped grants ([ADR-0296](../../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)).
    migration!("0118_grants"),
    // A placement's availability windows, dayparts ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md) decision 3).
    migration!("0119_catalog_placement_availability"),
    // Combos: an item kind, its tax and void overrides, and an option's allocation price ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
    migration!("0120_catalog_combos"),
    // A channel price rule may name a price list ([ADR-0300](../../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)).
    migration!("0121_catalog_price_list_rules"),
    // A price typed for an item on a price list ([ADR-0302](../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md) decision 1).
    migration!("0122_catalog_placement_list_prices"),
    // A role's discount ceiling per currency, the old figure kept as the fallback ([ADR-0303](../../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)).
    migration!("0123_role_discount_ceilings"),
    // The rollup kept in rows by day and by bill, the cursor in its own column ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)).
    migration!("0124_rollup_rows"),
    // How long events stay hot, the archive ledger and restore holds ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)).
    migration!("0125_event_retention"),
    // Every role that exists and grants `reports.shift.read_x` directly is given, once,
    // `reports.shift.read_expected_cash` directly, and every store whose people have been published is
    // queued for the cloud to publish them again
    // ([ADR-0315](../../../../docs/adr/0315-the-cash-a-drawer-should-hold-is-its-own-permission.md) decision 4).
    migration!("0126_roles_can_see_a_drawers_expected_cash"),
    // What each store's till has sold out, for the guest's QR menu ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md) decision 1).
    migration!("0127_qr_sold_out"),
    // A store's config versions in a table of their own, the head on the tree's row ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)).
    migration!("0128_config_tree_versions"),
    // Each QR table's order and read counters, shared by every replica ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md) decision 6).
    migration!("0129_qr_table_counts"),
    // What staff have done with each guest's QR order ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md) decision 2).
    migration!("0130_qr_order_progress"),
    migration!("0131_catalog_display_category_sort"),
    // A store's saved, unpublished node bodies ([ADR-0331](../../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).
    migration!("0132_config_node_drafts"),
    // When a queued guest order expires, and when the store was handed it ([ADR-0348](../../../../docs/adr/0348-a-guests-order-is-refused-while-the-store-is-silent-and-an-unhanded-one-expires.md)).
    migration!("0133_order_queue_expiry"),
];
