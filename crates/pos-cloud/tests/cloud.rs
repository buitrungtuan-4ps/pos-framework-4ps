// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `pos_cloud`'s ingest and rollup spine and its public `/v1` surface, against the in-memory fakes.
//!
//! The same handler code runs here against `pos-fakes` and, in the binary, against `store-postgres`
//! (ADR-0026) — so idempotent ingest, the materialised rollup read, and the `/v1` bearer check are
//! proven without a database, while the store-specific behaviour (RLS, partitioning, the rollup and
//! API-key tables) is proven by `store-postgres`'s own integration suite.
//!
//! This file only names the test files and re-exports what they share; each holds one subject.

// Each business area's route tests, in a directory beside this file.
#[path = "cloud/admin.rs"]
mod admin;
#[path = "cloud/admin_keys.rs"]
mod admin_keys;
#[path = "cloud/admin_management.rs"]
mod admin_management;
#[path = "cloud/alerts.rs"]
mod alerts;
#[path = "cloud/api_key_partner.rs"]
mod api_key_partner;
#[path = "cloud/archives.rs"]
mod archives;
mod assignment_contract;
#[path = "cloud/audit.rs"]
mod audit;
#[path = "cloud/capabilities.rs"]
mod capabilities;
#[path = "cloud/capability_flags.rs"]
mod capability_flags;
#[path = "cloud/catalog_availability.rs"]
mod catalog_availability;
#[path = "cloud/catalog_item_codes.rs"]
mod catalog_item_codes;
#[path = "cloud/catalog_items.rs"]
mod catalog_items;
#[path = "cloud/catalog_list_prices.rs"]
mod catalog_list_prices;
#[path = "cloud/catalog_menus.rs"]
mod catalog_menus;
#[path = "cloud/catalog_option_groups.rs"]
mod catalog_option_groups;
#[path = "cloud/catalog_price_rules.rs"]
mod catalog_price_rules;
#[path = "cloud/catalog_publish.rs"]
mod catalog_publish;
#[path = "cloud/catalog_quote.rs"]
mod catalog_quote;
#[path = "cloud/catalog_taxonomy.rs"]
mod catalog_taxonomy;
#[path = "cloud/cell_standing.rs"]
mod cell_standing;
#[path = "cloud/chain.rs"]
mod chain;
#[path = "cloud/change_checks.rs"]
mod change_checks;
#[path = "cloud/change_reader.rs"]
mod change_reader;
#[path = "cloud/config_drafts.rs"]
mod config_drafts;
#[path = "cloud/config_node_writes.rs"]
mod config_node_writes;
#[path = "cloud/config_nodes.rs"]
mod config_nodes;
#[path = "cloud/config_poll.rs"]
mod config_poll;
#[path = "cloud/config_preview.rs"]
mod config_preview;
#[path = "cloud/config_releases.rs"]
mod config_releases;
#[path = "cloud/config_rollback.rs"]
mod config_rollback;
#[path = "cloud/config_store.rs"]
mod config_store;
mod confirmed_values;
#[path = "cloud/connector_answers.rs"]
mod connector_answers;
#[path = "cloud/connectors.rs"]
mod connectors;
#[path = "cloud/countries.rs"]
mod countries;
#[path = "cloud/custom_values.rs"]
mod custom_values;
#[path = "cloud/device_activation.rs"]
mod device_activation;
#[path = "cloud/device_admitted.rs"]
mod device_admitted;
#[path = "cloud/device_claims.rs"]
mod device_claims;
#[path = "cloud/device_publish.rs"]
mod device_publish;
#[path = "cloud/device_revoke.rs"]
mod device_revoke;
#[path = "cloud/device_tills.rs"]
mod device_tills;
#[path = "cloud/devices.rs"]
mod devices;
#[path = "cloud/einvoices.rs"]
mod einvoices;
mod employee_contract;
#[path = "cloud/fake_admin.rs"]
mod fake_admin;
#[path = "cloud/fake_audit.rs"]
mod fake_audit;
#[path = "cloud/fake_catalog.rs"]
mod fake_catalog;
#[path = "cloud/fake_config_trees.rs"]
mod fake_config_trees;
#[path = "cloud/fake_devices.rs"]
mod fake_devices;
#[path = "cloud/fake_employees.rs"]
mod fake_employees;
#[path = "cloud/fake_fleet.rs"]
mod fake_fleet;
#[path = "cloud/fake_floor.rs"]
mod fake_floor;
#[path = "cloud/fake_inventory.rs"]
mod fake_inventory;
#[path = "cloud/fake_keys.rs"]
mod fake_keys;
#[path = "cloud/fake_media.rs"]
mod fake_media;
#[path = "cloud/fake_order_queue.rs"]
mod fake_order_queue;
#[path = "cloud/fake_ota.rs"]
mod fake_ota;
#[path = "cloud/fake_people.rs"]
mod fake_people;
#[path = "cloud/fake_reason_codes.rs"]
mod fake_reason_codes;
#[path = "cloud/fake_registry.rs"]
mod fake_registry;
#[path = "cloud/fake_releases.rs"]
mod fake_releases;
#[path = "cloud/fake_roles.rs"]
mod fake_roles;
#[path = "cloud/fake_rollups.rs"]
mod fake_rollups;
#[path = "cloud/fake_settings.rs"]
mod fake_settings;
#[path = "cloud/fake_store_groups.rs"]
mod fake_store_groups;
#[path = "cloud/fake_webhooks.rs"]
mod fake_webhooks;
#[path = "cloud/fee_menu_publish.rs"]
mod fee_menu_publish;
#[path = "cloud/fee_preview.rs"]
mod fee_preview;
#[path = "cloud/fees.rs"]
mod fees;
#[path = "cloud/fleet.rs"]
mod fleet;
#[path = "cloud/fleet_rows.rs"]
mod fleet_rows;
#[path = "cloud/floor.rs"]
mod floor;
#[path = "cloud/floor_stores.rs"]
mod floor_stores;
#[path = "cloud/floor_tree.rs"]
mod floor_tree;
#[path = "cloud/gateway_calls.rs"]
mod gateway_calls;
#[path = "cloud/gateway_endpoints.rs"]
mod gateway_endpoints;
#[path = "cloud/grants_fake.rs"]
mod grants_fake;
#[path = "cloud/held_request.rs"]
mod held_request;
#[path = "cloud/hq_rollups.rs"]
mod hq_rollups;
#[path = "cloud/ingest.rs"]
mod ingest;
#[path = "cloud/integration_health.rs"]
mod integration_health;
#[path = "cloud/integrations.rs"]
mod integrations;
#[path = "cloud/internal_routes.rs"]
mod internal_routes;
#[path = "cloud/inventory.rs"]
mod inventory;
#[path = "cloud/login_and_headers.rs"]
mod login_and_headers;
#[path = "cloud/media.rs"]
mod media;
#[path = "cloud/order_relay.rs"]
mod order_relay;
#[path = "cloud/ota_artifacts.rs"]
mod ota_artifacts;
#[path = "cloud/ota_handovers.rs"]
mod ota_handovers;
#[path = "cloud/ota_releases.rs"]
mod ota_releases;
#[path = "cloud/ota_report.rs"]
mod ota_report;
#[path = "cloud/ota_rollout.rs"]
mod ota_rollout;
#[path = "cloud/ota_self_test.rs"]
mod ota_self_test;
#[path = "cloud/package_compile.rs"]
mod package_compile;
#[path = "cloud/package_pin.rs"]
mod package_pin;
#[path = "cloud/packages.rs"]
mod packages;
#[path = "cloud/partner_refusals.rs"]
mod partner_refusals;
#[path = "cloud/people.rs"]
mod people;
#[path = "cloud/people_ceilings.rs"]
mod people_ceilings;
#[path = "cloud/people_enforced.rs"]
mod people_enforced;
#[path = "cloud/people_grants.rs"]
mod people_grants;
#[path = "cloud/people_pins.rs"]
mod people_pins;
#[path = "cloud/people_readiness.rs"]
mod people_readiness;
mod people_republish_contract;
#[path = "cloud/people_republisher.rs"]
mod people_republisher;
#[path = "cloud/people_roster.rs"]
mod people_roster;
#[path = "cloud/people_scopes.rs"]
mod people_scopes;
#[path = "cloud/people_stores.rs"]
mod people_stores;
#[path = "cloud/permission_catalogue.rs"]
mod permission_catalogue;
#[path = "cloud/pricing_contract.rs"]
mod pricing_contract;
#[path = "cloud/public_orders.rs"]
mod public_orders;
#[path = "cloud/public_v1.rs"]
mod public_v1;
#[path = "cloud/qr_menu.rs"]
mod qr_menu;
#[path = "cloud/qr_orders.rs"]
mod qr_orders;
#[path = "cloud/qr_status.rs"]
mod qr_status;
#[path = "cloud/qr_store_page.rs"]
mod qr_store_page;
#[path = "cloud/reason_codes.rs"]
mod reason_codes;
#[path = "cloud/reconcile.rs"]
mod reconcile;
#[path = "cloud/refusals.rs"]
mod refusals;
#[path = "cloud/registry.rs"]
mod registry;
#[path = "cloud/registry_apps.rs"]
mod registry_apps;
#[path = "cloud/report_coverage.rs"]
mod report_coverage;
#[path = "cloud/requests.rs"]
mod requests;
#[path = "cloud/revenue_exports.rs"]
mod revenue_exports;
#[path = "cloud/rollback_keeps_safety.rs"]
mod rollback_keeps_safety;
#[path = "cloud/sealing_keys.rs"]
mod sealing_keys;
#[path = "cloud/security_acts.rs"]
mod security_acts;
#[path = "cloud/settings.rs"]
mod settings;
#[path = "cloud/settings_apps.rs"]
mod settings_apps;
#[path = "cloud/settings_country.rs"]
mod settings_country;
#[path = "cloud/settings_held.rs"]
mod settings_held;
#[path = "cloud/settings_law.rs"]
mod settings_law;
#[path = "cloud/settings_nodes.rs"]
mod settings_nodes;
#[path = "cloud/settings_print_bindings.rs"]
mod settings_print_bindings;
#[path = "cloud/stale_writes.rs"]
mod stale_writes;
#[path = "cloud/store_groups.rs"]
mod store_groups;
#[path = "cloud/store_lan.rs"]
mod store_lan;
#[path = "cloud/store_pages.rs"]
mod store_pages;
#[path = "cloud/subjects.rs"]
mod subjects;
#[path = "cloud/sync.rs"]
mod sync;
#[path = "cloud/task_health.rs"]
mod task_health;
#[path = "cloud/tax_rates.rs"]
mod tax_rates;
#[path = "cloud/test_app.rs"]
mod test_app;
#[path = "cloud/translations.rs"]
mod translations;
#[path = "cloud/webhooks.rs"]
mod webhooks;

use capability_flags::config_capabilities_app;
use fake_admin::{FakeAdmin, admin_totp_code, provisioned_admin, provisioned_admin_as};
use fake_audit::{FakeAudit, create_tenant, last_trail_entry};
use fake_catalog::{FakeCatalog, FakeTaxRates, catalog_app, ulid_text};
use fake_config_trees::{
    ConfigRows, EmptyConfigTrees, FakeConfigTrees, running_document, seed_versions, version_count,
};
use fake_devices::{
    FakeActivations, FakeDevices, approved_device_version, create_terminal, device_app,
    device_publish_app, device_publish_app_with, device_revoke_app, propose_printer,
    published_deny_list, published_device,
};
use fake_employees::FakeEmployees;
use fake_fleet::{
    FakeFleet, FakeTaskHealth, fleet_app, fleet_app_with_audit, fleet_app_with_config, seen_ago,
};
use fake_floor::FakeFloor;
use fake_inventory::FakeInventory;
use fake_keys::{FakeKeys, issue_device_credential, issue_key, issue_store_key};
use fake_media::{FakeMedia, post_bytes_with_cookie};
use fake_order_queue::FakeOrderQueue;
use fake_ota::{
    FakeBlobs, FakeOtaArtifacts, TEST_TARGET, artifact_body, artifact_fixture, ota_app,
    ota_app_hosting, ota_app_with_audit,
};
use fake_people::{
    FakePeople, applied, assignment_body, people_app, people_app_with_audit,
    people_app_with_settings, people_preview_app, people_publish_app, post_assignment,
    publish_people, publish_report, seed_a_cashier, staff_at, versions_at,
};
use fake_reason_codes::FakeReasonCodes;
use fake_registry::{
    FakeRegistry, registry_app, registry_app_over_people, registry_app_with_audit, seed_store,
};
use fake_releases::{FakeReleases, FakeScheduledPublishes, config_release_app, draft_a_release};
use fake_roles::{FakeAssignments, FakeRoleTemplates};
use fake_rollups::FakeRollups;
use fake_settings::{
    FakeSettings, LOCKOUT_ATTEMPTS, NO_SHIFT_SELLING, archived_group, outcomes, put_number,
    sent_to, settings_app, settings_app_with, settings_app_with_packages, settings_brand,
    settings_group, settings_stores, tenant_layer_node, tenant_layer_session,
};
use fake_store_groups::{
    FakeCampaigns, FakeStoreGroups, author_a_menu, seed_menu_prerequisites, store_group_app,
    store_group_app_with_fees,
};
use fake_webhooks::FakeWebhooks;
use fleet_rows::store_in_handover;
use ingest::{FakeOwners, read_back};
use internal_routes::{FakeReconcile, event_ulid, internal_secret, post_internal};
use login_and_headers::login_rate_limited_router;
use ota_self_test::{FakeOtaReports, ota_report_app, report_body, store_report_app};
use public_orders::{FakeDirectory, generous_intake_limit, order_body, order_store};
use qr_orders::{qr_body, qr_table};
use registry_apps::{registry_app_over, starting_settings_over};
use requests::{
    admin_cookie, body_bytes, bump_with_if_match, cookie_pair, delete_with_cookie, etag_of, get,
    get_with_cookie, json_body, patch_with_cookie, patch_with_etag, patch_with_raw_if_match,
    post_config_with_etag, post_json, post_json_bearer, post_with_cookie, put_json,
    put_with_cookie, put_with_etag, text_body,
};
use settings_apps::{settings_compile_over, settings_preview_app, settings_registry};
use stale_writes::role_session_cookie;
use test_app::{
    ADMIN_PASSWORD, ADMIN_TOTP_SEED, FAKE_SECRET, NOW_MS, NOW_UNIX_SECS, SALT, app, app_all,
    app_full, app_with_admin, clock, dated, store_id, tenant,
};
