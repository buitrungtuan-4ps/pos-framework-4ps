// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud HTTP surface.
//!
//! Five kinds of route:
//!
//!  * `/health` — liveness; `/ready` — whether the database answers.
//!  * `/internal/*` — the ingest re-push target and the reconciliation diff the fleet uses
//!    (`docs/roadmap.md` P7): `/internal/ingest` (the primary production path is a store's own batch
//!    feed) and `/internal/reconcile` ([ADR-0040](../../../docs/adr/0040-reconciliation.md), an edge
//!    asking which ids the cloud is missing). Not part of the external contract, and not
//!    authenticated — reachable only on the cloud's own private network. Built by [`reconcile_router`]
//!    (its own state) and merged into the main router.
//!  * `/v1/*` — the **public** API external integrators build against. Every data route requires a
//!    scoped per-tenant API key ([`crate::auth::bearer`]) and answers only for the key's own tenant.
//!    Every `/v1` handler carries a [`utoipa::path`] annotation and every response type derives
//!    `utoipa::ToSchema`, so `/v1/openapi.json` is generated from the code and can never drift from
//!    it ([ADR-0019](../../../docs/adr/0019-openapi-generation.md)).
//!  * `/sync/*` — the **store-facing** surface a first-party store operates its own state on:
//!    pulling configuration ([ADR-0039](../../../docs/adr/0039-config-delivery.md), `read_config`
//!    scope) and proposing/reading its devices ([ADR-0041](../../../docs/adr/0041-device-onboarding.md),
//!    `manage_devices` scope, via [`device_router`]). Bearer-authed, tenant-isolated, and — being
//!    store operation rather than an integrator API — absent from the *integrator* OpenAPI
//!    document, like `/internal`.
//!  * `/admin/*` — the **interactive** super-admin surface ([`crate::auth::admin`],
//!    [ADR-0034](../../../docs/adr/0034-super-admin-auth.md)): a two-factor login that issues a
//!    host-only session cookie, the session guard the rest of the admin routes stand behind, and —
//!    behind that guard — provisioning of scoped per-tenant API keys ([ADR-0037](../../../docs/adr/0037-api-keys.md)):
//!    issue (returning the token once), list, and revoke; authoring the four-level configuration
//!    tree ([ADR-0033](../../../docs/adr/0033-config-tree.md)): publish a level of a store's tree
//!    (validated, versioned) and read its effective document; and registering webhook endpoints
//!    ([ADR-0032](../../../docs/adr/0032-webhooks.md)): register a destination (SSRF-vetted, returning
//!    the signing secret once), list, and delete; resolving device-onboarding proposals
//!    ([ADR-0041](../../../docs/adr/0041-device-onboarding.md), via [`device_router`]): list the
//!    pending queue and approve or reject; and authoring the translation grid
//!    ([ADR-0043](../../../docs/adr/0043-translation-grid.md), via [`translation_router`]): read and
//!    replace a tenant's localized strings, `en`-validated. Not part of the *integrator* contract,
//!    so it is absent from `/v1/openapi.json` — but it has a generated document of its own at
//!    `/admin/openapi.json` ([`crate::openapi_admin`], roadmap v3 B5), because a fork writing its
//!    own console needs the routes, parameters and outcomes written down.
//!
//! # One error shape, arriving in slices
//!
//! Every failure should answer the AIP-193 envelope `pos-proto` defines — `{"error":{code,status,
//! message,details}}` — and [`api_error`] is the only way this module builds one, so the status
//! line and the body cannot disagree. ADR-0026 §27 chose that shape when this surface was small;
//! the surface then grew to roughly six hundred error paths writing plain text, which is what
//! roadmap v3 Q3 is converting.
//!
//! It converts in reviewable groups rather than one commit, so **for the duration some handlers
//! answer the envelope and the rest answer plain text**. That is a known intermediate state, not a
//! disagreement about the target, and it is safe because no consumer depends on the shape: the
//! console's `failure()` reads the envelope, the config publish's `{"violations":[…]}` and raw text
//! alike, and `cloud-sync-http` maps cloud failures on HTTP status alone and never parses a body.
//! Converted so far: every per-domain error helper (`*_error_response`, `*_entropy_unavailable`,
//! `activation_refused`, [`too_many_login_attempts`], `admin_service_unavailable`) and
//! [`error_response`]. Remaining: the inline validation refusals written at each handler — also the
//! ones that will carry field-level `details`, which is why they are their own slice.
//!
//! The router is generic over its collaborators — the [`EventStore`], the [`RollupStore`], the
//! [`ApiKeyStore`], the [`AdminStore`], the [`ConfigTreeStore`], the [`WebhookEndpointStore`], and the
//! [`ClockSource`] — bundled in [`CloudApp`]. Tests drive it against `pos-fakes` and the binary serves
//! it over `store-postgres` with the identical handler code (ADR-0026).

use core::fmt;
use hex::{hex_decode_32, hex_digest, hex_encode};
pub use security_headers::security_headers;
use std::collections::BTreeSet;
use std::sync::Arc;
use throttle::{
    ACTIVATE_MAX_ATTEMPTS, ACTIVATE_WINDOW_SECS, CLAIM_COLLECT_MAX_POLLS,
    CLAIM_COLLECT_WINDOW_SECS, CONNECTOR_MAX_PER_CLIENT, CONNECTOR_WINDOW_SECS,
    DEFAULT_TRUSTED_PROXY_HOPS, too_many_login_attempts,
};
pub use throttle::{SyncThrottle, throttle_sync};
pub(crate) use throttle::{client_ip, too_many_requests};

use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;

use pos_ports::PortError;
use pos_ports::event_store::EventStore;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::envelope::{EventEnvelope, RawPayload};

use crate::audit::{AuditRecorder, NoopAuditRecorder};
use crate::auth::admin::{AdminContext, AdminStore};
use crate::auth::apikey::{ApiKeyAdminStore, ApiKeyId, ApiKeyStore, Scope};
use crate::auth::enrol::{TOTP_SECRET_BYTES, constant_time_eq};
use crate::auth::password::hash_password;
use crate::auth::rate_limit::SlidingRateLimiter;
use crate::cloud::Cloud;
use crate::config::InternalSecret;
use crate::config_tree::ConfigTreeStore;
use crate::config_tree::prerequisites_for;
use crate::dashboard::RollupStore;
use crate::openapi::ApiDoc;

pub(crate) mod admin;
mod admitted_devices;
pub(crate) mod alerts;
mod archives;
mod authored_layer;
pub(crate) mod campaigns;
pub(crate) mod cell;
pub(crate) mod cell_standing;
mod chain;
pub(crate) mod change_checks;
mod change_reader;
mod cloud_routes;
pub(crate) mod config_drafts;
pub(crate) mod config_nodes;
pub(crate) mod config_publish;
pub(crate) mod countries;
mod custom_values;
mod delivery_reconciliation;
pub(crate) mod einvoices;
pub(crate) mod fleet;
mod grid_keys;
mod grid_sync;
pub(crate) mod health;
mod hex;
pub(crate) mod integrations;
mod lease_bump;
pub(crate) mod locale_node;
pub(crate) mod ota;
pub(crate) mod ota_rollout;
mod packages;
mod reason_codes;
pub(crate) mod reconcile;
pub(crate) mod reconcile_days;
pub(crate) mod registry;
mod release_schedule;
pub mod reports_live;
mod security_headers;
mod settings;
mod settings_confirm;
mod store_groups;
pub(crate) mod store_lan;
pub(crate) mod subjects;
mod sync;
mod throttle;
pub mod well_known;

// The console's OpenAPI document (`crate::openapi_admin`) names each documented handler by its
// path here: the handler itself where this module calls it, and the `__path_*` item utoipa derives
// beside it, re-exported `pub(crate)` from the area that now holds the handler.

pub use admin::audit_router;
pub use admin::key_status_router;
pub(crate) use admin::{
    __path_admin_generate_recovery_codes, __path_admin_login, __path_admin_logout,
    __path_admin_recovery_codes_status, __path_admin_reenrol_totp, __path_admin_session,
    __path_admin_setup, __path_admin_whoami, admin_generate_recovery_codes, admin_login,
    admin_logout, admin_recovery_codes_status, admin_reenrol_totp, admin_session, admin_setup,
    admin_whoami,
};
use admin::{
    admin_accept_invite, admin_create_api_key, admin_invite_admin, admin_list_admins,
    admin_list_api_keys, admin_list_invites, admin_list_sessions, admin_revoke_api_key,
    admin_revoke_invite, admin_revoke_other_sessions, admin_revoke_session, admin_rotate_api_key,
    admin_set_admin_role, admin_set_admin_status,
};
pub(crate) use admitted_devices::__path_admin_admitted_devices;
use admitted_devices::admin_admitted_devices;
pub use alerts::alerts_router;
pub(crate) use archives::__path_admin_list_store_archives;
pub(crate) use archives::{__path_receive_store_archive, __path_serve_store_archive_key};
pub use archives::{store_archive_admin_router, store_archive_router};
use campaigns::scheduled_error_response;
pub use campaigns::{
    campaign_router, config_campaigns_router, scheduled_publish_router, voucher_router,
};
pub use catalog::{catalog_publish_router, catalog_router};
pub use cell::cell_router;
pub use cell_standing::cell_standing_router;
pub(crate) use chain::__path_admin_chain_findings;
pub use chain::chain_router;
pub use change_checks::config_check_router;
pub use change_reader::ChangeReader;
pub use config_drafts::{DraftNodes, config_drafts_router};
pub use config_nodes::{
    config_channels_router, config_locale_router, config_store_profile_router, config_tax_router,
    einvoice_symbol_router,
};
pub(crate) use config_publish::{
    __path_admin_cancel_release, __path_admin_config_nodes, __path_admin_create_release,
    __path_admin_list_releases, __path_admin_read_release, __path_admin_schedule_release,
};
use config_publish::{
    ConfigPreview, LoadedTree, ReleaseNodeRequest, ReleaseState, ScheduleReleaseRequest,
    admin_config_nodes, admin_config_rollback, admin_config_version_effective,
    admin_config_versions, config_redacted_for, if_match_config, load_tree_for_write,
    preview_config_node, publish_config_nodes, publish_nodes, release_error_response,
    release_report_response, release_target_stores, release_target_timezones, unresolvable_moment,
};
use config_publish::{admin_config_effective, admin_config_publish};
pub use config_publish::{config_preview_router, config_release_router};
pub(crate) use config_publish::{publish_config_nodes_with, strip_tree_version};
pub use countries::country_router;
pub use custom_values::custom_value_report_router;
pub(crate) use custom_values::{
    __path_admin_custom_value_summary, __path_admin_custom_value_summary_csv,
};
pub(crate) use delivery_reconciliation::__path_admin_delivery_reconciliation;
use delivery_reconciliation::admin_delivery_reconciliation;
pub(crate) use delivery_reconciliation::published_vendors;
pub(crate) use devices::{
    __path_admin_revoke_device, __path_admin_set_printer_paper,
    __path_admin_set_terminal_device_class, __path_admin_set_terminal_float,
    __path_admin_set_terminal_receipt,
};
pub use devices::{
    activation_router, claim_router, claim_router_issuing, device_publish_router,
    device_revoke_router, device_router,
};
pub use einvoices::einvoices_router;
pub use fees::fees_router;
pub(crate) use fees::{
    __path_admin_create_fee, __path_admin_delete_fee, __path_admin_effective_fees,
    __path_admin_list_fees, __path_admin_preview_fees, __path_admin_publish_fees,
    __path_admin_put_fee,
};
pub(crate) use fleet::__path_admin_acknowledge_region;
pub use fleet::fleet_router;
pub use floor::{floor_publish_router, floor_router, table_qr_router};
pub(crate) use grid_sync::__path_serve_store_grid;
pub use grid_sync::store_grid_router;
pub use health::{health_router, ready_router};
pub(crate) use integrations::{
    __path_admin_create_connection, __path_admin_delete_connection, __path_admin_get_connection,
    __path_admin_list_connections, __path_admin_list_providers, __path_admin_publish_integrations,
    __path_admin_update_connection,
};
pub(crate) use integrations::{
    __path_admin_create_gateway_endpoint, __path_admin_delete_gateway_endpoint,
    __path_admin_get_gateway_endpoint, __path_admin_list_gateway_endpoints,
    __path_admin_update_gateway_endpoint,
};
pub(crate) use integrations::{__path_admin_integration_health, __path_admin_test_connection};
pub use integrations::{
    HttpsReach, Reach, config_integrations_router, connection_router, gateway_endpoint_router,
    integration_health_router, provider_catalogue_router,
};
use integrations::{
    admin_delete_webhook, admin_enable_webhook, admin_list_webhooks, admin_register_webhook,
};
pub use inventory::{config_inventory_router, inventory_router};
pub use media::media_router;
pub use ota::{
    ota_artifact_router, ota_release_admin_router, ota_release_fetch_router, ota_report_router,
};
pub use ota_rollout::ota_config_router;
pub use packages::package_router;
pub(crate) use packages::{
    __path_admin_create_package, __path_admin_dry_run_package_version,
    __path_admin_list_package_versions, __path_admin_list_packages,
    __path_admin_publish_package_version,
};
pub use people::{
    capabilities_router, config_capabilities_router, leavers_router, people_publish_router,
    people_router, permissions_readiness_router,
};
pub(crate) use reason_codes::{
    __path_admin_create_reason_code, __path_admin_delete_reason_code, __path_admin_get_reason_code,
    __path_admin_list_reason_codes, __path_admin_publish_reason_codes,
    __path_admin_update_reason_code,
};
pub use reason_codes::{config_reason_codes_router, reason_code_router};
pub use reconcile::reconcile_router;
pub use registry::registry_router;
pub use reports_live::{CountedUpTo, ReportsLive, reports_live_router};
use setting_refusal::save_if_confirmed;
pub use store_lan::{StoreLanDevices, store_lan_router};
pub(crate) use sync::{
    __path_edge_config_sync, __path_edge_events_hello, __path_edge_heartbeat,
    __path_edge_publish_events,
};
pub use sync::{MAX_PUBLISHED_EVENTS, MAX_PUBLISHED_EVENTS_BYTES};
use sync::{edge_config_sync, edge_events_hello, edge_heartbeat, edge_publish_events};
// What the people, fee, settings, store-group and release routes refuse a registry failure with.
use pos_cloud_config::route::registry_error_response;
pub(crate) use settings::{
    __path_admin_apply_country_defaults, __path_admin_apply_setting_presets,
    __path_admin_choose_package, __path_admin_clear_setting, __path_admin_effective_settings,
    __path_admin_enforce_permissions, __path_admin_list_settings, __path_admin_pause_permissions,
    __path_admin_publish_settings, __path_admin_put_setting, __path_admin_setting_lowering,
    __path_admin_settings_catalogue, __path_admin_store_countries, __path_admin_store_package,
    __path_admin_till_catalogue,
};
pub use settings::{
    CATCH_UP_QUEUE, HeldSettings, HoldFuture, PackageCatchUp, RollbackSettings, SettingsCompile,
    SettingsNodes, SettingsPlan, SettingsRules, SwitchStores, package_catch_up,
    permissions_switch_router, rollback_settings, settings_compile, settings_republish,
    settings_router, starting_settings,
};
use store_groups::unknown_batch_node;
pub(crate) use store_groups::{
    __path_admin_create_store_group, __path_admin_list_store_group_batches,
    __path_admin_list_store_groups, __path_admin_publish_to_store_group,
    __path_admin_read_store_group_batch, __path_admin_set_store_group_members,
    __path_admin_update_store_group,
};
pub use store_groups::{BatchNode, BatchNodePlan, batch_nodes, store_group_router};
pub use subjects::subjects_router;
pub use tax_rates::tax_rate_router;
pub use translations::translation_router;

// The error envelope and its helpers live in pos-cloud-api; `crate::http::api_error` and the rest
// stay importable from here.
use pos_cloud_reports::revenue::{
    admin_export_revenue, admin_export_revenue_fees, admin_export_revenue_tax,
    admin_revenue_by_store, admin_revenue_daily,
};
use pos_cloud_reports::rollups::{
    admin_daily_rollups, admin_export_rollups, admin_reports_check, admin_rollups_reset,
    daily_rollups,
};
use pos_cloud_reports::state::ReportsState;
// The console's permission check, tenant query and audit entry live in pos-cloud-api, and the
// rollup refusals in pos-cloud-reports; `crate::http::require_permission` and the rest still work.
use crate::till_names::PublishedTillNames;
pub(crate) use pos_cloud_api::console::{audit_action, mint_ulid};
pub(crate) use pos_cloud_api::response::{
    api_error, api_error_with_details, parse_ulid_fields, service_unavailable,
};
// The refusals, paging and conditional-write helpers every area's routes share live in
// pos-cloud-api too; imported here, so `crate::http::not_found` and the rest still name them.
use pos_cloud_api::conditional::{
    EntityTagRefusal, already_exists, if_match, parse_entity_tag, version_mismatch,
    versioned_created, versioned_ok,
};
use pos_cloud_api::console::random_hex_32;
// What the configuration routes share, and the settings refusals, live in pos-cloud-config;
// imported here, so `crate::http::read_store_node_as_run` and the rest still name them.
use pos_cloud_api::paged::{
    offset_without_limit_refusal, page_bound_refusal, paged_ok, parse_page,
};
use pos_cloud_api::refusal::{
    FieldRefusal, accepted_tokens, enum_refusal, not_found, parse_optional_ulid, present_param,
    unprocessable_violations,
};
use pos_cloud_config::route::{
    PublishedConfig, RegistryTenantQuery, config_store_error_response, entity_status_refusal,
    mint_version_id, no_published_configuration, parse_config_level, parse_entity_status,
    read_store_node_as_run,
};
use pos_cloud_config::setting_refusal;
// The inventory routes live in pos-cloud-inventory; imported under the module's old name, so
// `crate::http::inventory::…` still names them.
use pos_cloud_inventory::routes as inventory;
// The device routes live in pos-cloud-devices; imported under the module's old name, so
// `crate::http::devices::…` still names them. The admitted-device roster stays here.
use pos_cloud_devices::routes as devices;
// Moved to pos-cloud-catalog (ADR-0170 decision 4, ADR-0175); imported under their old names, so
// `crate::http::catalog::…` and the routers keep their paths.
use pos_cloud_catalog::routes::{catalog, fees, media, tax_rates, translations};
// Moved to pos-cloud-floor; imported under its old name, so `crate::http::floor::…` and the
// routers keep their paths.
use pos_cloud_floor::routes as floor;
// Moved to pos-cloud-people; imported under its old name, so `crate::http::people::…` and the
// routers keep their paths.
use pos_cloud_people::routes as people;
use pos_cloud_reports::xz::admin_xz_report;

use crate::registry::RegistryStore;
// These are ADR-0125 config releases — a named set of config publishes going out to a set of shops.
// They import under their own plain spelling, which they could not do while `crate::ota` also
// exported a `ReleaseStore`; that one is `ArtifactStore` now, so the alias this import used to carry
// is gone and the reader no longer has to hold two meanings of one word at once.
use crate::store_groups::StoreGroupStore;
use crate::webhook::WebhookEndpointStore;
use utoipa::OpenApi as _;

/// The super-admin session TTL a [`CloudApp`] uses when the binary does not override it. Eight hours,
/// matching [`crate::config`]'s default; `main.rs` threads the configured value in via
/// [`CloudApp::with_admin_session_ttl_secs`].
const DEFAULT_ADMIN_SESSION_TTL_SECS: u64 = 8 * 60 * 60;

/// How long a console-admin invitation stays acceptable when the binary does not override it — three
/// days, long enough to hand the copy-invite-link over out-of-band without leaving a stale
/// credential-granting token valid indefinitely ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md)).
const DEFAULT_ADMIN_INVITE_TTL_SECS: u64 = 3 * 24 * 60 * 60;

/// How long a console-admin session may sit idle before it expires when the binary does not override
/// it — thirty minutes, the sliding idle window bounded by the absolute session cap
/// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4). `main.rs` threads the
/// configured value in via [`CloudApp::with_admin_session_idle_ttl_secs`].
const DEFAULT_ADMIN_SESSION_IDLE_TTL_SECS: u64 = 30 * 60;

/// How many `/v1/orders` calls one tenant may make within the window before a `429`, when the binary
/// does not override it (roadmap **Q5**). Sized for a marketplace at a real lunch rush with room to
/// spare — a busy store takes single-digit orders a minute, and this is a whole tenant's allowance.
const DEFAULT_ORDERS_MAX_REQUESTS: usize = 300;

/// The sliding rate-limit window for `/v1/orders`, in seconds, when the config does not say — one
/// minute, so [`DEFAULT_ORDERS_MAX_REQUESTS`] reads as "five orders a second per integrator".
const DEFAULT_ORDERS_WINDOW_SECS: u64 = 60;

/// How many store-facing `/sync/*` requests one client connection may make within the window before
/// a `429`, when the binary does not override it (roadmap **Q5**).
const DEFAULT_SYNC_MAX_REQUESTS: usize = 600;

/// The sliding rate-limit window for `/sync/*`, in seconds, when the config does not say — one
/// minute. With [`DEFAULT_SYNC_MAX_REQUESTS`] that is ten requests a second sustained from one
/// connection: roughly fifty times what a healthy store generates (a five-second relay poll plus
/// occasional config and heartbeat traffic), and far below what a tight retry loop does.
const DEFAULT_SYNC_WINDOW_SECS: u64 = 60;

/// How many `/admin/login` attempts one client may make within the window before a `429`, when the
/// binary does not override it ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 5).
const DEFAULT_ADMIN_LOGIN_MAX_ATTEMPTS: usize = 10;

/// The sliding `/admin/login` rate-limit window, in seconds, when the binary does not override it.
const DEFAULT_ADMIN_LOGIN_WINDOW_SECS: u64 = 5 * 60;

/// How many one-time recovery codes a generation issues at once
/// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 6) — ten, the familiar
/// batch, enough to survive several lost-authenticator events before regenerating.
const RECOVERY_CODE_COUNT: usize = 10;

/// Everything a request handler needs, bundled so the router carries one state type: the event
/// store's application layer, the materialised rollup read model, the API-key store the `/v1` bearer
/// check consults, the super-admin store the `/admin` login and session guard use, the config-tree
/// store the `/admin` config routes author, the webhook-endpoint store the `/admin` webhook routes
/// register into, and the clock the checks verify time against.
///
/// Cloneable and cheap to clone — each collaborator is itself a shared handle (a pool, an `Arc`), so
/// a clone talks to the same backing store.
pub struct CloudApp<S, R, K, C, A, T, W> {
    cloud: Cloud<S>,
    pub(crate) rollups: R,
    pub(crate) keys: K,
    pub(crate) clock: C,
    pub(crate) admin: A,
    pub(crate) config_trees: T,
    webhooks: W,
    admin_session_ttl_secs: u64,
    admin_session_idle_ttl_secs: u64,
    admin_invite_ttl_secs: u64,
    admin_setup_token: Option<String>,
    /// The `/internal` shared secret (ADR-0097). `Option` only so `CloudApp::new` can be built
    /// before it is supplied; `CloudConfig::validate` refuses to boot without it, and a `None` here
    /// refuses every `/internal` request rather than admitting one.
    internal_shared_secret: Option<InternalSecret>,
    login_rate_limiter: SlidingRateLimiter,
    /// The `/sync/*` limiter (roadmap **Q5**), keyed on the client connection and checked before
    /// authentication. Its own limiter, not the login one: a store polling hard must not be able to
    /// lock an admin out of the console.
    sync_rate_limiter: SlidingRateLimiter,
    /// The `/v1/orders` limiter (roadmap **Q5**), keyed on the caller's tenant and checked after
    /// authentication. Handed to the intake sub-router through [`Self::orders_rate_limiter`].
    orders_rate_limiter: SlidingRateLimiter,
    /// How many proxies in front of this process are trusted to have appended to `X-Forwarded-For`
    /// ([ADR-0090](../../../docs/adr/0090-tls-postures.md)). It is the rate limit's client key, so
    /// it belongs to the deployment's TLS posture rather than to this code.
    trusted_proxy_hops: usize,
    /// The console audit recorder ([ADR-0069](../../../docs/adr/0069-audit-trail.md)). Defaults to a
    /// no-op, so a route can always record unconditionally; the binary wires the real store in.
    pub(crate) audit: Arc<dyn AuditRecorder>,
    /// Where a rollback writes back the setting values it restored, so a later settings publish
    /// keeps them (ADR-0246 decision 1). `None` restores the tree alone.
    rollback_settings: Option<Arc<dyn RollbackSettings>>,
    /// The hosts a webhook may be registered for (ADR-0287 decision 5); empty admits any.
    webhook_hosts: crate::webhook::AllowedHosts,
}

impl<S, R, K, C, A, T, W> fmt::Debug for CloudApp<S, R, K, C, A, T, W> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The collaborators are opaque handles — a pool, a key store, a clock — and some hold
        // secrets, so the fields are deliberately elided rather than rendered.
        formatter.debug_struct("CloudApp").finish_non_exhaustive()
    }
}

impl<S, R, K, C, A, T, W> Clone for CloudApp<S, R, K, C, A, T, W>
where
    S: Clone,
    R: Clone,
    K: Clone,
    C: Clone,
    A: Clone,
    T: Clone,
    W: Clone,
{
    fn clone(&self) -> Self {
        Self {
            cloud: self.cloud.clone(),
            rollups: self.rollups.clone(),
            keys: self.keys.clone(),
            clock: self.clock.clone(),
            admin: self.admin.clone(),
            config_trees: self.config_trees.clone(),
            webhooks: self.webhooks.clone(),
            admin_session_ttl_secs: self.admin_session_ttl_secs,
            admin_session_idle_ttl_secs: self.admin_session_idle_ttl_secs,
            admin_invite_ttl_secs: self.admin_invite_ttl_secs,
            admin_setup_token: self.admin_setup_token.clone(),
            internal_shared_secret: self.internal_shared_secret.clone(),
            login_rate_limiter: self.login_rate_limiter.clone(),
            sync_rate_limiter: self.sync_rate_limiter.clone(),
            orders_rate_limiter: self.orders_rate_limiter.clone(),
            trusted_proxy_hops: self.trusted_proxy_hops,
            audit: Arc::clone(&self.audit),
            rollback_settings: self.rollback_settings.clone(),
            webhook_hosts: self.webhook_hosts.clone(),
        }
    }
}

impl<S, R, K, C, A, T, W> CloudApp<S, R, K, C, A, T, W> {
    /// Bundles the collaborators into one shareable application state, with the default super-admin
    /// session TTL ([`CloudApp::with_admin_session_ttl_secs`] overrides it) and a default login
    /// rate-limiter ([`CloudApp::with_login_rate_limit`] overrides it).
    pub fn new(
        cloud: Cloud<S>,
        rollups: R,
        keys: K,
        clock: C,
        admin: A,
        config_trees: T,
        webhooks: W,
    ) -> Self {
        Self {
            cloud,
            rollups,
            keys,
            clock,
            admin,
            config_trees,
            webhooks,
            admin_session_ttl_secs: DEFAULT_ADMIN_SESSION_TTL_SECS,
            admin_session_idle_ttl_secs: DEFAULT_ADMIN_SESSION_IDLE_TTL_SECS,
            admin_invite_ttl_secs: DEFAULT_ADMIN_INVITE_TTL_SECS,
            admin_setup_token: None,
            internal_shared_secret: None,
            login_rate_limiter: SlidingRateLimiter::new(
                DEFAULT_ADMIN_LOGIN_MAX_ATTEMPTS,
                DEFAULT_ADMIN_LOGIN_WINDOW_SECS,
            ),
            sync_rate_limiter: SlidingRateLimiter::new(
                DEFAULT_SYNC_MAX_REQUESTS,
                DEFAULT_SYNC_WINDOW_SECS,
            ),
            orders_rate_limiter: SlidingRateLimiter::new(
                DEFAULT_ORDERS_MAX_REQUESTS,
                DEFAULT_ORDERS_WINDOW_SECS,
            ),
            trusted_proxy_hops: DEFAULT_TRUSTED_PROXY_HOPS,
            audit: Arc::new(NoopAuditRecorder),
            rollback_settings: None,
            webhook_hosts: crate::webhook::AllowedHosts::default(),
        }
    }

    /// Sets the console audit recorder ([ADR-0069](../../../docs/adr/0069-audit-trail.md)); the binary
    /// wraps its `store-postgres` audit store and threads it in. Left unset, mutations are not audited
    /// (a no-op recorder), the posture the fakes-backed tests use unless they assert on audit.
    #[must_use]
    pub fn with_audit(mut self, audit: Arc<dyn AuditRecorder>) -> Self {
        self.audit = audit;
        self
    }

    /// Sets how long an issued super-admin session stays valid, in seconds — the binary threads the
    /// configured value in ([`crate::config::CloudConfig::admin_session_ttl_secs`]).
    #[must_use]
    pub const fn with_admin_session_ttl_secs(mut self, secs: u64) -> Self {
        self.admin_session_ttl_secs = secs;
        self
    }

    /// Sets how long an admin session may sit idle before it expires, in seconds — the sliding idle
    /// window bounded by [`Self::with_admin_session_ttl_secs`]; the binary threads the configured
    /// value in ([`crate::config::CloudConfig::admin_session_idle_ttl_secs`]).
    #[must_use]
    pub const fn with_admin_session_idle_ttl_secs(mut self, secs: u64) -> Self {
        self.admin_session_idle_ttl_secs = secs;
        self
    }

    /// Sets the `/admin/login` rate limit — at most `max_attempts` sign-in attempts per client within
    /// a `window_secs` sliding window ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md)
    /// slice 5); the binary threads the configured values in
    /// ([`crate::config::CloudConfig::admin_login_max_attempts`],
    /// [`crate::config::CloudConfig::admin_login_window_secs`]).
    #[must_use]
    pub fn with_login_rate_limit(mut self, max_attempts: usize, window_secs: u64) -> Self {
        self.login_rate_limiter = SlidingRateLimiter::new(max_attempts, window_secs);
        self
    }

    /// Sets the `/sync/*` rate limit — at most `max_requests` store-facing requests per client
    /// connection within a `window_secs` sliding window (roadmap **Q5**); the binary threads the
    /// configured values in ([`crate::config::CloudConfig::sync_max_requests`],
    /// [`crate::config::CloudConfig::sync_window_secs`]).
    ///
    /// Sized for a **wedged** store, not a busy one: a healthy box polls the relay every five
    /// seconds and pulls config far less often, so the default leaves an order of magnitude of
    /// headroom. What it stops is a box stuck in a tight retry loop — the shape the fork checklist
    /// already documents as "`403` on every poll, every five seconds" — costing the cloud a
    /// database round trip per iteration for every shop that ends up in that state.
    /// Sets the `/v1/orders` rate limit — at most `max_requests` intake calls per **tenant** within
    /// a `window_secs` sliding window (roadmap **Q5**); the binary threads the configured values in
    /// ([`crate::config::CloudConfig::orders_max_requests`],
    /// [`crate::config::CloudConfig::orders_window_secs`]).
    ///
    /// Per tenant rather than per connection because the intake is a shared resource between
    /// integrators: the thing worth preventing is one marketplace's runaway retry loop consuming the
    /// capacity the others need, and a tenant is the identity the bearer key proves.
    #[must_use]
    pub fn with_orders_rate_limit(mut self, max_requests: usize, window_secs: u64) -> Self {
        self.orders_rate_limiter = SlidingRateLimiter::new(max_requests, window_secs);
        self
    }

    /// Sets the `/sync/*` rate limit — see [`Self::with_orders_rate_limit`] for why the two
    /// surfaces are keyed differently.
    #[must_use]
    pub fn with_sync_rate_limit(mut self, max_requests: usize, window_secs: u64) -> Self {
        self.sync_rate_limiter = SlidingRateLimiter::new(max_requests, window_secs);
        self
    }

    /// The state [`throttle_sync`] runs on, for the binary to layer over the composed service.
    ///
    /// Handed out rather than layered inside [`router`] because the `/sync` routes are merged into a
    /// service the binary assembles: layering here would throttle only the routes this router owns
    /// and silently miss the relay's, which live in their own sub-router.
    #[must_use]
    pub fn sync_throttle(&self) -> SyncThrottle<C>
    where
        C: Clone,
    {
        SyncThrottle {
            limiter: self.sync_rate_limiter.clone(),
            activate_limiter: SlidingRateLimiter::new(ACTIVATE_MAX_ATTEMPTS, ACTIVATE_WINDOW_SECS),
            collect_limiter: SlidingRateLimiter::new(
                CLAIM_COLLECT_MAX_POLLS,
                CLAIM_COLLECT_WINDOW_SECS,
            ),
            connector_limiter: SlidingRateLimiter::new(
                CONNECTOR_MAX_PER_CLIENT,
                CONNECTOR_WINDOW_SECS,
            ),
            trusted_proxy_hops: self.trusted_proxy_hops,
            clock: self.clock.clone(),
        }
    }

    /// The `/v1/orders` limiter, for [`crate::orders::orders_router`] — the intake carries its own
    /// state, so it takes a clone rather than reaching into [`CloudApp`].
    #[must_use]
    pub fn orders_rate_limiter(&self) -> SlidingRateLimiter {
        self.orders_rate_limiter.clone()
    }

    /// Sets how long a console-admin invitation stays acceptable, in seconds — the binary threads the
    /// configured value in ([`crate::config::CloudConfig::admin_invite_ttl_secs`]).
    #[must_use]
    pub const fn with_admin_invite_ttl_secs(mut self, secs: u64) -> Self {
        self.admin_invite_ttl_secs = secs;
        self
    }

    /// Sets how many proxies in front of this process are trusted to have appended to
    /// `X-Forwarded-For` — the binary threads the configured value in
    /// ([`crate::config::CloudConfig::trusted_proxy_hops`],
    /// [ADR-0090](../../../docs/adr/0090-tls-postures.md)).
    ///
    /// This is the `/admin/login` rate limit's client key. One is correct behind the bundled Caddy
    /// alone; a deployment where TLS terminates further upstream has two, and `bootstrap.sh` derives
    /// the value from `TLS_MODE` so nobody has to remember it. `0` is refused at config load.
    #[must_use]
    pub const fn with_trusted_proxy_hops(mut self, hops: usize) -> Self {
        self.trusted_proxy_hops = hops;
        self
    }

    /// Sets the webhook host allow-list registration is held to (ADR-0287 decision 5).
    #[must_use]
    pub fn with_webhook_allowed_hosts(mut self, hosts: crate::webhook::AllowedHosts) -> Self {
        self.webhook_hosts = hosts;
        self
    }

    /// Sets the one-time super-admin setup token that gates first-boot enrolment
    /// ([ADR-0045](../../../docs/adr/0045-first-boot-admin-enrolment.md)) — the binary threads in the
    /// configured value ([`crate::config::CloudConfig::admin_setup_token`]). `None` leaves
    /// `/admin/setup` disabled (a `404`), the posture once an admin is enrolled and the token removed.
    #[must_use]
    pub fn with_admin_setup_token(mut self, token: Option<String>) -> Self {
        self.admin_setup_token = token;
        self
    }

    /// The shared secret `/internal/ingest` requires
    /// ([ADR-0097](../../../docs/adr/0097-internal-route-authentication.md)).
    #[must_use]
    pub fn with_internal_shared_secret(mut self, secret: Option<InternalSecret>) -> Self {
        self.internal_shared_secret = secret;
        self
    }

    /// Sets where a rollback writes back the setting values it restored ([`rollback_settings`]),
    /// so a later settings publish cannot undo it (ADR-0246 decision 1).
    #[must_use]
    pub fn with_rollback_settings(mut self, settings: Arc<dyn RollbackSettings>) -> Self {
        self.rollback_settings = Some(settings);
        self
    }
}

/// The reporting routes' part of the application state (ADR-0170 decision 4): what a report handler
/// reads, cloned out of the whole application per request, as axum clones the application itself.
impl<S, R, K, C, A, T, W> axum::extract::FromRef<CloudApp<S, R, K, C, A, T, W>>
    for ReportsState<R, K, C, A, PublishedTillNames<T>>
where
    R: Clone,
    K: Clone,
    C: Clone,
    A: Clone,
    T: Clone,
{
    fn from_ref(app: &CloudApp<S, R, K, C, A, T, W>) -> Self {
        Self {
            rollups: app.rollups.clone(),
            keys: app.keys.clone(),
            clock: app.clock.clone(),
            admin: app.admin.clone(),
            audit: Arc::clone(&app.audit),
            till_names: PublishedTillNames(app.config_trees.clone()),
        }
    }
}

/// Builds the cloud router over `app`: every area's routes ([`cloud_routes`]), then the state, then
/// the security headers.
pub fn router<S, R, K, C, A, T, W>(app: CloudApp<S, R, K, C, A, T, W>) -> Router
where
    S: EventStore + Clone + Send + Sync + 'static,
    S::Tx: Send,
    R: RollupStore + Clone + Send + Sync + 'static,
    K: ApiKeyStore + ApiKeyAdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    W: WebhookEndpointStore + Clone + Send + Sync + 'static,
{
    cloud_routes::all_routes::<S, R, K, C, A, T, W>()
        .with_state(app)
        // The admin-console security headers ([ADR-0067] slice 5) on every response this router
        // serves — which is *only* this router. `main.rs` applies the same layer to the
        // fully-composed service, which is what actually reaches the SPA fallback and the merged
        // `/admin` sub-routers; this line covered neither, and until production-readiness **S3** the
        // comment here claimed otherwise while `main.rs` carried no such layer. Both are kept: the
        // headers are `insert`ed, so applying the middleware twice sets the same values once.
        .layer(axum::middleware::from_fn(security_headers))
}

/// Liveness: answers as soon as the process is serving.
async fn health() -> &'static str {
    "ok"
}

/// The range a store's `event_log_days` may take (ADR-0145): the `retention` node's own, which the
/// edge reads the node through and ignores a value outside of ([`pos_proto::retention`]).
pub use pos_proto::retention::EVENT_LOG_DAYS;

/// `GET /admin/campaigns/{id}/vouchers`: the tenant, plus the optional paging bounds.
///
/// `limit`/`offset` are declared here rather than flattened in from a shared struct — see
/// [`parse_page`] for why that is not a choice — but they are only *read* there, so the rule for what
/// they accept lives in one place even though the field names are repeated per route.
#[derive(Debug, Clone, Deserialize)]
struct VoucherListQuery {
    /// The tenant whose vouchers to list (a 26-character ULID).
    tenant_id: String,
    /// How many codes to return. **Absent means unpaged**: every code, as an array.
    #[serde(default)]
    limit: Option<String>,
    /// How many codes to skip. Only meaningful with `limit`.
    #[serde(default)]
    offset: Option<String>,
}

/// The generated OpenAPI document for the public `/v1` surface.
async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

/// Ingests a batch of event envelopes, idempotently. Internal (the reconciliation re-push target),
/// so it is deliberately absent from the public OpenAPI document and requires the
/// `X-Pos-Internal-Key` shared secret
/// ([ADR-0097](../../../docs/adr/0097-internal-route-authentication.md)) on top of the proxy denies
/// both deploy lanes apply — neither control replaces the other.
async fn ingest<S, R, K, C, A, T, W>(
    State(app): State<CloudApp<S, R, K, C, A, T, W>>,
    headers: HeaderMap,
    Json(events): Json<Vec<EventEnvelope<RawPayload>>>,
) -> Response
where
    S: EventStore + Clone + Send + Sync + 'static,
    S::Tx: Send,
    // R, K, C, A are unused here, but the shared `CloudApp` state must be `Clone + Send + Sync` for
    // the `State` extractor, and that decomposes to every field being so.
    R: Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    C: Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    W: Clone + Send + Sync + 'static,
{
    if let Err(refusal) = internal_guard(app.internal_shared_secret.as_ref(), &headers) {
        return refusal;
    }
    match app.cloud.ingest(&events).await {
        Ok(outcome) => (StatusCode::OK, Json(outcome)).into_response(),
        Err(error) => error_response(&error),
    }
}

/// A header's value as a trimmed `&str`, or `None` when it is absent or not valid UTF-8.
/// The header the three `/internal/*` routes require
/// ([ADR-0097](../../../docs/adr/0097-internal-route-authentication.md)).
///
/// Its own header rather than `Authorization`, because that space is `pos_<ULID>_<secret>` and
/// resolves to a `Grant` carrying the tenant every `/sync` handler reads. A tenantless shared secret
/// has no `Grant` to be, so reusing the header would put a second parse branch inside the one
/// function that answers *who is calling*. The `X-Pos-` spelling is the edge↔cloud family's, kept
/// because both sides must agree on it; the **published** header table drops the `X-` prefix
/// (roadmap **Q5**, RFC 6648), and a header an integrator writes against belongs to that table.
pub(crate) const INTERNAL_KEY_HEADER: &str = "X-Pos-Internal-Key";

/// Refuses a request to an `/internal` route that does not carry the shared secret.
///
/// The refusal is a `404` with one wording for every failure — absent header, wrong value, and (once
/// `CloudConfig::validate` guarantees the secret is set) any future "not configured" case are
/// indistinguishable to a caller. That is not tidiness: `403` confirms the route is there, which is
/// exactly what the two proxy denies refuse to confirm and what ADR-0050 refuses on activation. A
/// caller who belongs here has the key.
///
/// The comparison is `constant_time_eq`, the same one `/admin/setup` uses.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the 404 the handler returns, the shape `parse_ulid_fields` already carries this expectation for"
)]
fn internal_guard(expected: Option<&InternalSecret>, headers: &HeaderMap) -> Result<(), Response> {
    // `None` is unreachable in a booted process — `CloudConfig::validate` refuses to start without
    // the secret — but it refuses rather than admits, so a fork that wires the router by hand gets a
    // closed route instead of an open one.
    let Some(expected) = expected else {
        tracing::warn!("refused an /internal request: no shared secret is configured");
        return Err(api_error(ErrorStatus::NotFound, "no such route"));
    };
    let presented = header_str(headers, INTERNAL_KEY_HEADER).unwrap_or_default();
    if constant_time_eq(presented, expected.expose()) {
        return Ok(());
    }
    // The route, never the header value or the body: the bodies here carry tenant and store ids.
    tracing::warn!("refused an /internal request without a valid key");
    Err(api_error(ErrorStatus::NotFound, "no such route"))
}

fn header_str<'h>(headers: &'h HeaderMap, name: &str) -> Option<&'h str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Parses wire scope names strictly, returning the first unknown name rather than dropping it — the
/// deny-by-default read tolerance is wrong for a write, where a typo would silently grant nothing.
fn parse_scopes(names: &[String]) -> Result<BTreeSet<Scope>, String> {
    let mut scopes = BTreeSet::new();
    for name in names {
        let scope = Scope::from_wire(name).ok_or_else(|| name.clone())?;
        scopes.insert(scope);
    }
    Ok(scopes)
}

/// Mints an API-key id from `now_ms`, or `None` if the OS entropy source is unavailable.
fn mint_api_key_id(now_ms: i64) -> Option<ApiKeyId> {
    mint_ulid(now_ms).map(ApiKeyId::new)
}

/// A response with `status` and one `Set-Cookie` header. A cookie this code built is always a valid
/// header value, so a failure to parse it is impossible; the `unwrap_or_else` keeps a fabricated
/// bad value from taking the process down rather than papering over a real one.
fn set_cookie_response(status: StatusCode, cookie: &str) -> Response {
    let mut response = status.into_response();
    let value =
        HeaderValue::from_str(cookie).unwrap_or_else(|_| HeaderValue::from_static("invalid"));
    response.headers_mut().insert(SET_COOKIE, value);
    response
}

/// Mints a session token: 256 CSPRNG bits as lowercase hex, or `None` if the OS entropy source is
/// unavailable — in which case the caller must fail closed rather than issue a guessable token.
fn mint_session_token() -> Option<String> {
    random_hex_32()
}

/// Mints a fresh super-admin credential from OS entropy: a [`TOTP_SECRET_BYTES`]-byte TOTP secret and
/// the Argon2id PHC hash of `password` under a fresh 16-byte CSPRNG salt. `None` if the OS entropy
/// source is unavailable or hashing fails — the caller then fails closed rather than provision a
/// credential built on weak randomness.
fn mint_credential(password: &str) -> Option<([u8; TOTP_SECRET_BYTES], String)> {
    let mut secret = [0_u8; TOTP_SECRET_BYTES];
    getrandom::fill(&mut secret).ok()?;
    let mut salt_bytes = [0_u8; 16];
    getrandom::fill(&mut salt_bytes).ok()?;
    let phc = hash_password(password, &salt_bytes).ok()?;
    Some((secret, phc))
}

/// Maps a [`PortError`] to an HTTP response, so a caller retries the retryable statuses (`503`,
/// `429`) and not the terminal ones.
///
/// The status comes from [`ErrorStatus::http_code`] rather than a match written here. The match this
/// replaced sent four caller-fault statuses — `NotFound`, `AlreadyExists`, `PermissionDenied`,
/// `Unauthenticated` — to `500`, which would have told a client its own bad request was the
/// server's fault and invited a retry that could never succeed. Only one handler reaches this today
/// (`ingest`) and none of those four is reachable from it, so nothing was actually mis-answering;
/// the point of deriving the code is that the next caller cannot inherit the trap.
fn error_response(error: &PortError) -> Response {
    api_error(error.status(), error.to_string())
}

#[cfg(test)]
mod client_ip_tests;

#[cfg(test)]
mod qr_node_tests;

// The preview tests below reach the prerequisite check through `super`, as they did when it lived in
// this file; the import sits below the file's first `#[cfg(test)]`, with the other test code.
#[cfg(test)]
use pos_cloud_config::publish::{check_prerequisites, only_settings};

#[cfg(test)]
mod preview_diff_tests;

#[cfg(test)]
mod absence_tests;

#[cfg(test)]
mod closed_set_tests;

#[cfg(test)]
mod optional_ulid_tests;

#[cfg(test)]
mod error_envelope_tests;

#[cfg(test)]
mod console_config_redaction_tests;

#[cfg(test)]
mod audit_read_redaction_tests;

#[cfg(test)]
mod settings_catalogue_tests;
