// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Settings (`/admin/settings`, ADR-0160 decision 3): the catalogue, a tenant's values at each
//! scope, the effective values at a store, presets, and their publish.
//!
//! The state, the router and the scope, audit and error helpers are here.

use core::future::Future;
use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use catalogue::{admin_list_settings, admin_settings_catalogue};
use effective::admin_effective_settings;
use lowering::admin_setting_lowering;
use pos_cloud_catalog::translations::TranslationStore;
use pos_country::CountryRegistry;
use pos_proto::WireEnum;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::settings::SettingScope;
use presets::{CountrySettingValues, admin_apply_setting_presets, country_setting_values};
use publish::{SettingPublishResult, admin_publish_settings};
use values::{admin_clear_setting, admin_put_setting};

use crate::audit::AuditRecorder;
use crate::auth::admin::AdminStore;
use crate::config_tree::ConfigTreeStore;
use crate::http::Json;
use crate::registry::RegistryStore;
use crate::settings::SettingsStore;
use crate::settings_republish::SettingsRepublish;
use crate::starting_settings::StartingSettings;
use crate::store_groups::StoreGroupStore;
use pos_cloud_api::response::StoresPublished;
use pos_cloud_config::package_pin::SettingsPackages;

// `pub(super)`: the unit tests in `http.rs` and `settings_confirm.rs` reach the catalogue entry.
pub(super) mod catalogue;
mod catch_up;
mod compile;
mod country_defaults;
mod country_law;
mod effective;
mod lowering;
mod package_pin;
mod package_status;
mod permissions_switch;
mod presets;
mod print_bindings;
mod publish;
mod receipt;
mod rollback_hold;
mod store_countries;
mod values;
mod wording_catalogue;

// The handlers the console's OpenAPI document names.
pub(crate) use catalogue::{__path_admin_list_settings, __path_admin_settings_catalogue};
pub use catch_up::{CATCH_UP_QUEUE, PackageCatchUp};
pub use compile::{SettingsCompile, SettingsNodes, SettingsPlan};
pub(crate) use country_defaults::__path_admin_apply_country_defaults;
pub(crate) use effective::__path_admin_effective_settings;
pub(crate) use package_pin::__path_admin_choose_package;
pub(crate) use package_status::__path_admin_store_package;
pub(crate) use permissions_switch::{
    __path_admin_enforce_permissions, __path_admin_pause_permissions,
};
pub use permissions_switch::{SwitchStores, permissions_switch_router};
pub(crate) use presets::__path_admin_apply_setting_presets;
pub(crate) use presets::as_node_value;
pub(crate) use publish::__path_admin_publish_settings;
pub use rollback_hold::{HeldSettings, HoldFuture, RollbackSettings, rollback_settings};
pub(crate) use store_countries::__path_admin_store_countries;
pub(in crate::http) use values::{layer_value_refusal, missing_own_permission_for_layer};
pub(crate) use wording_catalogue::__path_admin_till_catalogue;
// Moved to pos-cloud-config with the tenant layout; imported here, so the settings routes and
// their callers keep reaching them through `super` and `crate::http`.
pub(crate) use lowering::__path_admin_setting_lowering;
use pos_cloud_config::route::setting_scope_refusal;
pub(in crate::http) use pos_cloud_config::route::settings_store_error_response;
pub(crate) use values::{__path_admin_clear_setting, __path_admin_put_setting};

// --- Settings (`/admin/settings`, ADR-0160 decision 3) -----------------------------------------

/// The collaborators the settings routes need: the values; the registry and the store groups that
/// say which stores a value reaches; the config trees the resolved values are written onto; each
/// compiled-in country's values for a new store; and the admin, clock and audit every route carries.
#[derive(Clone)]
struct SettingsState<St, Rg, Grp, Cfg, A, C> {
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
    /// What each country pack gives a new store, computed once from the compiled registry at
    /// start-up (ADR-0183): the registry does not change while the process runs.
    country_values: Arc<CountrySettingValues>,
    /// The tenant grid and the compiled-in countries a receipt template is checked against
    /// (ADR-0207 decision 3).
    receipt: receipt::ReceiptChecks,
    /// The setting values each compiled-in country's law forbids (ADR-0223 decision 3).
    country_forbidden: Arc<country_law::CountryForbidden>,
}

/// What the settings routes check a value against beyond the register.
#[derive(Debug)]
pub struct SettingsRules<Tr> {
    /// Every country compiled into the cloud.
    pub countries: CountryRegistry,
    /// The tenants' translation grids.
    pub translations: Tr,
}

/// Builds the settings sub-router
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 3).
///
/// A value is written once, at the tenant, a brand, a country, a store group or one store, and every
/// store it reaches is republished in the same request: each one's resolved values are composed onto its
/// Tenant layer ([`crate::settings::tenant_layer_nodes`]), so they merge with the nodes the console
/// publishes on the Store layer. Reads are behind [`ConsolePermission::Read`](crate::auth::console_rbac::ConsolePermission::Read); a write publishes, so
/// it is behind [`ConsolePermission::PublishConfig`](crate::auth::console_rbac::ConsolePermission::PublishConfig), like every node publish.
///
/// `rules` holds what a value is checked against beyond the register: the compiled countries, whose
/// packs give a new store's values before the register's presets (ADR-0183) and whose required
/// sections a receipt template may not turn off, and the tenant grid a receipt template's keys must
/// be in (ADR-0207).
pub fn settings_router<St, Rg, Grp, Cfg, A, C, Tr>(
    rules: SettingsRules<Tr>,
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Router
where
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    Tr: TranslationStore + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/settings/lowering",
            get(admin_setting_lowering::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/settings/catalogue",
            get(admin_settings_catalogue::<St, Rg, Grp, Cfg, A, C>),
        )
        // The till's shipped messages, for the console's wording editor (ADR-0273).
        .route(
            "/admin/settings/wording/till-catalogue",
            get(wording_catalogue::admin_till_catalogue::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/settings",
            get(admin_list_settings::<St, Rg, Grp, Cfg, A, C>)
                .put(admin_put_setting::<St, Rg, Grp, Cfg, A, C>)
                .delete(admin_clear_setting::<St, Rg, Grp, Cfg, A, C>),
        )
        // The store's choice among the package versions it is allowed (ADR-0189 decision 2): the
        // one way `package.chosen_version_id` is written.
        .route(
            "/admin/stores/{store_id}/package",
            get(package_status::admin_store_package::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/stores/{store_id}/package/choice",
            axum::routing::put(package_pin::admin_choose_package::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/settings/effective",
            get(admin_effective_settings::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/settings/presets",
            post(admin_apply_setting_presets::<St, Rg, Grp, Cfg, A, C>),
        )
        // Each store's published country, and a country pack's seed for its country (ADR-0318).
        .route(
            "/admin/settings/store-countries",
            get(store_countries::admin_store_countries::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/settings/country-defaults",
            post(country_defaults::admin_apply_country_defaults::<St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/settings/publish",
            post(admin_publish_settings::<St, Rg, Grp, Cfg, A, C>),
        )
        .with_state(SettingsState {
            settings,
            registry,
            groups,
            config_trees,
            admin,
            clock,
            audit,
            country_values: Arc::new(country_setting_values(&rules.countries)),
            country_forbidden: Arc::new(country_law::country_forbidden(&rules.countries)),
            receipt: receipt::ReceiptChecks::new(&rules.countries, rules.translations),
        })
}

/// The hand-off the OTA report route gives each reporting store, and the worker that catches a
/// waiting store's package up once its release meets the pinned version
/// ([ADR-0189](../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 5).
/// The caller spawns the worker; it ends when every hand-off is dropped.
pub fn package_catch_up<St, Rg, Grp, Cfg, A, C>(
    countries: &CountryRegistry,
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> (
    PackageCatchUp,
    impl Future<Output = ()> + Send + 'static + use<St, Rg, Grp, Cfg, A, C>,
)
where
    St: SettingsStore + SettingsPackages + Send + Sync + 'static,
    Rg: RegistryStore + Send + Sync + 'static,
    Grp: StoreGroupStore + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Send + Sync + 'static,
    A: Send + Sync + 'static,
    C: ClockSource + Send + Sync + 'static,
{
    let (hand_off, receiver) = PackageCatchUp::channel();
    let state = SettingsState::without_grid(
        countries,
        settings,
        registry,
        groups,
        config_trees,
        admin,
        clock,
        audit,
    );
    (hand_off, catch_up::run(state, receiver))
}

/// What `POST /admin/stores` gives the store it creates: the new-store values, over the same stores
/// the settings routes use ([`crate::starting_settings`], ADR-0266 decision 1).
pub fn starting_settings<St, Rg, Grp, Cfg, A, C>(
    countries: &CountryRegistry,
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Arc<dyn StartingSettings>
where
    St: SettingsStore + SettingsPackages + Send + Sync + 'static,
    Rg: RegistryStore + Send + Sync + 'static,
    Grp: StoreGroupStore + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Send + Sync + 'static,
    A: Send + Sync + 'static,
    C: ClockSource + Send + Sync + 'static,
{
    Arc::new(presets::PresetGiver {
        state: SettingsState::without_grid(
            countries,
            settings,
            registry,
            groups,
            config_trees,
            admin,
            clock,
            audit,
        ),
    })
}

/// What the locale publish republishes when a store's country changes, over the same stores the
/// settings routes use ([`crate::settings_republish`], ADR-0318 decision 4).
pub fn settings_republish<St, Rg, Grp, Cfg, A, C>(
    countries: &CountryRegistry,
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Arc<dyn SettingsRepublish>
where
    St: SettingsStore + SettingsPackages + Send + Sync + 'static,
    Rg: RegistryStore + Send + Sync + 'static,
    Grp: StoreGroupStore + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Send + Sync + 'static,
    A: Send + Sync + 'static,
    C: ClockSource + Send + Sync + 'static,
{
    Arc::new(presets::PresetGiver {
        state: SettingsState::without_grid(
            countries,
            settings,
            registry,
            groups,
            config_trees,
            admin,
            clock,
            audit,
        ),
    })
}

/// What `POST /admin/config/preview` compiles its `settings` node through: one store's settings as
/// a settings publish would write them, over the same stores the settings routes use
/// ([ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md) decision 2).
pub fn settings_compile<St, Rg, Grp, Cfg, A, C>(
    countries: &CountryRegistry,
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Arc<dyn SettingsCompile>
where
    St: SettingsStore + SettingsPackages + Send + Sync + 'static,
    Rg: RegistryStore + Send + Sync + 'static,
    Grp: StoreGroupStore + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Send + Sync + 'static,
    A: Send + Sync + 'static,
    C: ClockSource + Send + Sync + 'static,
{
    Arc::new(presets::PresetGiver {
        state: SettingsState::without_grid(
            countries,
            settings,
            registry,
            groups,
            config_trees,
            admin,
            clock,
            audit,
        ),
    })
}

impl<St, Rg, Grp, Cfg, A, C> SettingsState<St, Rg, Grp, Cfg, A, C> {
    /// The state for work outside a request, which checks no receipt template against a tenant's
    /// grid: the package catch-up and a new store's values.
    fn without_grid(
        countries: &CountryRegistry,
        settings: St,
        registry: Rg,
        groups: Grp,
        config_trees: Cfg,
        admin: A,
        clock: C,
        audit: Arc<dyn AuditRecorder>,
    ) -> Self {
        Self {
            settings,
            registry,
            groups,
            config_trees,
            admin,
            clock,
            audit,
            country_values: Arc::new(country_setting_values(countries)),
            country_forbidden: Arc::new(country_law::country_forbidden(countries)),
            receipt: receipt::ReceiptChecks::without_grid(countries),
        }
    }
}

impl<St, Rg, Grp, Cfg, A, C> SettingsState<St, Rg, Grp, Cfg, A, C>
where
    Rg: RegistryStore,
    Grp: StoreGroupStore,
    Cfg: ConfigTreeStore,
{
    /// Where the tenant's stores sit, their countries included (ADR-0318), or the `503` to answer.
    async fn layout(&self, tenant_id: TenantId) -> Result<publish::TenantLayout, Response> {
        publish::TenantLayout::load(&self.registry, &self.groups, &self.config_trees, tenant_id)
            .await
    }
}

/// The `200` a write answers: every store it reached and how its publish went.
fn publish_results_response(results: &[SettingPublishResult]) -> Response {
    (
        StatusCode::OK,
        Json(StoresPublished {
            stores: results.to_vec(),
        }),
    )
        .into_response()
}

/// What the audit trail names a value by: its setting, its scope and the id it was written for.
fn setting_audit_id(setting_key: &str, scope: SettingScope, scope_id: &str) -> String {
    format!("{setting_key} {scope} {scope_id}")
}

/// Reads a scope token, refusing anything but the five scopes.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
fn parse_setting_scope(token: &str) -> Result<SettingScope, Response> {
    match SettingScope::from_wire(token.trim()) {
        Some(SettingScope::Unspecified) | None => Err(setting_scope_refusal()),
        Some(scope) => Ok(scope),
    }
}
