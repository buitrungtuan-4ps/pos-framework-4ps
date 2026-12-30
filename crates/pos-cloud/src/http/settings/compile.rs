// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a settings publish would write at one store, for `POST /admin/config/preview`'s `settings`
//! node ([ADR-0323](../../../../../docs/adr/0323-settings-are-authored-then-published.md)
//! decision 2).
//!
//! The preview route holds the seam below without a settings-store type parameter, as the locale
//! publish holds [`SettingsRepublish`](crate::settings_republish::SettingsRepublish). It compiles
//! through [`StoreSettings`], the same compile `POST /admin/settings/publish` writes, so a value
//! saved with `publish: false` shows as pending exactly when a publish would change the store.

use core::future::Future;
use core::pin::Pin;

use axum::response::Response;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};

use super::presets::PresetGiver;
use super::publish::{StoreSettings, TenantLayout};
use super::settings_store_error_response;
use crate::config_tree::{ConfigTreeState, ConfigTreeStore};
use crate::http::not_found;
use crate::registry::RegistryStore;
use crate::settings::{SettingValue, SettingsStore};
use crate::store_groups::StoreGroupStore;
use pos_cloud_config::package_pin::SettingsPackages;

/// The nodes a settings publish writes on one store's Tenant layer.
pub type SettingsNodes = Vec<(String, serde_json::Value)>;

/// A boxed future, because a trait object cannot return `impl Future`.
type Boxed<'a, T> = Pin<Box<dyn Future<Output = Result<T, Response>> + Send + 'a>>;

/// Compiles stores' settings as a settings publish would, behind an object-safe seam.
pub trait SettingsCompile: Send + Sync {
    /// Reads the chain's saved settings and where its stores sit, once for however many stores are
    /// compiled from them.
    ///
    /// # Errors
    ///
    /// The `503` when the settings, the registry, the store groups or the configuration store cannot
    /// be read.
    fn plan(&self, tenant: TenantId) -> Boxed<'_, Box<dyn SettingsPlan + '_>>;
}

/// A chain's saved settings, read once.
pub trait SettingsPlan: Send + Sync {
    /// The nodes a settings publish to `store` would write on `tree`'s Tenant layer, resolved where
    /// the store sat when the plan was read. Writes nothing.
    ///
    /// # Errors
    ///
    /// The `404` when the tenant has no such store.
    fn compile<'a>(
        &'a self,
        store: StoreId,
        tree: Option<&'a ConfigTreeState>,
    ) -> Boxed<'a, SettingsNodes>;
}

/// [`SettingsCompile`]'s plan over the settings store it was read from.
struct ChainSettings<'s, St> {
    settings: &'s St,
    tenant: TenantId,
    layout: TenantLayout,
    values: Vec<SettingValue>,
}

impl<St: SettingsPackages + Send + Sync> SettingsPlan for ChainSettings<'_, St> {
    fn compile<'a>(
        &'a self,
        store: StoreId,
        tree: Option<&'a ConfigTreeState>,
    ) -> Boxed<'a, SettingsNodes> {
        Box::pin(async move {
            if self.layout.placement(store).is_none() {
                return Err(not_found("store"));
            }
            let compiled = StoreSettings::compile(
                self.settings,
                self.tenant,
                &self.layout,
                &self.values,
                store,
            )
            .await;
            Ok(compiled.nodes_on(tree))
        })
    }
}

impl<St, Rg, Grp, Cfg, A, C> SettingsCompile for PresetGiver<St, Rg, Grp, Cfg, A, C>
where
    St: SettingsStore + SettingsPackages + Send + Sync,
    Rg: RegistryStore + Send + Sync,
    Grp: StoreGroupStore + Send + Sync,
    Cfg: ConfigTreeStore + Send + Sync,
    A: Send + Sync,
    C: ClockSource + Send + Sync,
{
    fn plan(&self, tenant: TenantId) -> Boxed<'_, Box<dyn SettingsPlan + '_>> {
        Box::pin(async move {
            let layout = self.state.layout(tenant).await?;
            let values = self
                .state
                .settings
                .list(tenant)
                .await
                .map_err(|error| settings_store_error_response(&error))?;
            Ok(Box::new(ChainSettings {
                settings: &self.state.settings,
                tenant,
                layout,
                values,
            }) as Box<dyn SettingsPlan + '_>)
        })
    }
}
