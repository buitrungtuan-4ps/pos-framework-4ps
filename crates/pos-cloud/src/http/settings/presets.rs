// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/settings/presets`: a preset's values applied to a store.

use core::future::Future;
use core::pin::Pin;
use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{api_error, parse_ulid_fields};
use pos_country::{CountryRegistry, SettingDefaultValue};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::settings::SettingScope;
use pos_proto::wire_enum::Open;
use serde::Deserialize;

use super::publish::{SettingPublishOutcome, SettingPublishResult, publish_settings_to};
use super::{SettingsState, settings_store_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::locale_node::published_country;
use crate::http::{Json, not_found};
use crate::registry::RegistryStore;
use crate::settings::SettingsStore;
use crate::settings_republish::{SettingsRepublish, SettingsRepublishUnavailable};
use crate::starting_settings::{NewStoreValues, StartingSettings, StartingSettingsUnavailable};
use crate::store_groups::StoreGroupStore;
use pos_cloud_config::package_pin::SettingsPackages;

/// What each compiled-in country pack gives a new store: per country, each setting key and its value
/// as the setting's node carries it (ADR-0183).
pub(super) type CountrySettingValues = BTreeMap<CountryCode, BTreeMap<String, serde_json::Value>>;

/// Reads every compiled-in pack's [`setting_defaults`](pos_country::CountryModule::setting_defaults)
/// into [`CountrySettingValues`].
pub(super) fn country_setting_values(countries: &CountryRegistry) -> CountrySettingValues {
    countries
        .modules()
        .map(|module| {
            let values = module
                .setting_defaults()
                .into_iter()
                .map(|seeded| (seeded.setting_key.to_owned(), as_node_value(seeded.value)))
                .collect();
            (module.country_code(), values)
        })
        .collect()
}

/// A pack's value as the JSON a setting's node carries, which is what the register checks. Also
/// what `GET /admin/countries` lists, so the console offers the value the presets route writes.
pub(crate) fn as_node_value(value: SettingDefaultValue) -> serde_json::Value {
    match value {
        SettingDefaultValue::Choice(token) => serde_json::Value::from(token),
        SettingDefaultValue::Int(number) => serde_json::Value::from(number),
        SettingDefaultValue::Bool(on) => serde_json::Value::from(on),
    }
}

/// The country named by `code` when its pack gives `setting_key` exactly `value`, which a write
/// that says it came from the pack records as its source; `None` otherwise, so a value the pack
/// does not give is a person's (ADR-0183).
pub(super) fn pack_gave(
    countries: &CountrySettingValues,
    code: Option<&str>,
    setting_key: &str,
    value: &serde_json::Value,
) -> Option<CountryCode> {
    let country = CountryCode::parse(code?.trim()).ok()?;
    let given = countries.get(&country)?.get(setting_key)?;
    (given == value).then_some(country)
}

/// A store to publish settings to, or every store of the tenant.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SettingsStoreRequest {
    pub(super) tenant_id: String,
    #[serde(default)]
    pub(super) store_id: Option<String>,
}

/// What applying a preset answers: the settings it wrote, and how publishing to the store went.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(super) struct PresetsApplied {
    /// The setting keys the preset wrote.
    pub(super) applied: Vec<String>,
    /// One result per store the write reached.
    stores: Vec<SettingPublishResult>,
}

#[utoipa::path(
    post,
    path = "/admin/settings/presets",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.config.publish"))),
    request_body(
        content = SettingsStoreRequest, description = "The tenant and the store to give the new-store values",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = PresetsApplied, description = "Each setting with a new-store value that the store did not \
                                      already set is written at the store's own scope, and the \
                                      store republished. A setting's value is the store's country \
                                      pack's, when its published locale names a country whose \
                                      pack gives one, and otherwise the register's preset. The \
                                      body lists the settings written and the store's publish \
                                      outcome"),
        (status = 400, description = "tenant_id or store_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such store", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the \
                                      config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `POST /admin/settings/presets` — gives a store the values the owner chose for a new store
/// (ADR-0160 decision 1), which the console calls when it creates one.
///
/// Each setting's value is the store's country pack's, when the store's published `locale` names a
/// country and its pack gives one, then the register's preset, then nothing (ADR-0183 decision 3).
/// A store that has published no locale is given the presets alone.
///
/// Only settings the store does not set itself, and its country does not set for the tenant
/// (ADR-0318 decision 8), are written, so calling it twice, or on a store an operator has already
/// configured, changes nothing the operator chose.
pub(super) async fn admin_apply_setting_presets<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<SettingsStoreRequest>,
) -> Response
where
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let store_field = request.store_id.clone().unwrap_or_default();
    let (tenant_id, store_id) = match parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("store_id", &store_field),
    ]) {
        Ok([tenant_id, store_id]) => (TenantId::new(tenant_id), StoreId::new(store_id)),
        Err(refusal) => return refusal,
    };
    let given = match give_presets(&state, tenant_id, store_id).await {
        Ok(given) => given,
        Err(refusal) => return refusal,
    };
    let store_scope_id = store_id.to_string();
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "setting.presets.apply",
        "store",
        &store_scope_id,
        None,
        Some(serde_json::json!({ "settings": given.applied })),
    )
    .await;
    (StatusCode::OK, Json(given)).into_response()
}

/// Writes each new-store value `store_id` does not already set at its own scope, then republishes
/// it: the work of `POST /admin/settings/presets`, shared with the store a
/// `POST /admin/stores` creates ([`crate::starting_settings`]). Authorisation and the audit entry
/// are the caller's.
pub(super) async fn give_presets<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    store_id: StoreId,
) -> Result<PresetsApplied, Response>
where
    St: SettingsStore + SettingsPackages,
    Rg: RegistryStore,
    Grp: StoreGroupStore,
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    let layout = state.layout(tenant_id).await?;
    let Some(placement) = layout.placement(store_id) else {
        return Err(not_found("store"));
    };
    let country = placement.country_code;
    let country_values = country.and_then(|country| state.country_values.get(&country));
    let held = state
        .settings
        .list(tenant_id)
        .await
        .map_err(|error| settings_store_error_response(&error))?;
    let store_scope_id = store_id.to_string();
    let mut applied = Vec::new();
    for setting in pos_proto::settings::register() {
        let key = setting.key();
        let from_pack = country_values.and_then(|values| values.get(&key).cloned());
        let pack_country_code = country.filter(|_| from_pack.is_some());
        let Some(preset) = from_pack.or_else(|| setting.preset_value()) else {
            continue;
        };
        // Set at the store already, or at its country: the store inherits a country value rather
        // than holding a copy that would hide the country's later changes (ADR-0318 decision 8).
        let already = held.iter().any(|value| {
            value.setting_key == key
                && match value.scope.known() {
                    SettingScope::Store => value.scope_id == store_scope_id,
                    SettingScope::Country => country.is_some_and(|c| c.as_str() == value.scope_id),
                    _ => false,
                }
        });
        if already {
            continue;
        }
        let value = crate::settings::SettingValue {
            setting_key: key.clone(),
            scope: Open::from_known(SettingScope::Store),
            scope_id: store_scope_id.clone(),
            value: preset,
            update_time: state.clock.now(),
            pack_country_code,
        };
        if let Err(error) = state.settings.put(tenant_id, &value).await {
            return Err(settings_store_error_response(&error));
        }
        applied.push(key);
    }
    let results = publish_settings_to(state, tenant_id, &layout, &[store_id]).await;
    Ok(PresetsApplied {
        applied,
        stores: results,
    })
}

/// [`StartingSettings`] over the settings routes' own stores: what `POST /admin/stores` gives the
/// store it creates ([`give_presets`]).
pub(super) struct PresetGiver<St, Rg, Grp, Cfg, A, C> {
    pub(super) state: SettingsState<St, Rg, Grp, Cfg, A, C>,
}

impl<St, Rg, Grp, Cfg, A, C> StartingSettings for PresetGiver<St, Rg, Grp, Cfg, A, C>
where
    St: SettingsStore + SettingsPackages + Send + Sync,
    Rg: RegistryStore + Send + Sync,
    Grp: StoreGroupStore + Send + Sync,
    Cfg: ConfigTreeStore + Send + Sync,
    A: Send + Sync,
    C: ClockSource + Send + Sync,
{
    fn give<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
    ) -> Pin<
        Box<dyn Future<Output = Result<NewStoreValues, StartingSettingsUnavailable>> + Send + 'a>,
    > {
        Box::pin(async move {
            give_presets(&self.state, tenant, store)
                .await
                .map(|given| NewStoreValues {
                    published: given
                        .stores
                        .iter()
                        .all(|store| store.outcome != SettingPublishOutcome::Failed),
                    applied: given.applied,
                })
                .map_err(|_refusal| StartingSettingsUnavailable)
        })
    }
}

impl<St, Rg, Grp, Cfg, A, C> SettingsRepublish for PresetGiver<St, Rg, Grp, Cfg, A, C>
where
    St: SettingsStore + SettingsPackages + Send + Sync,
    Rg: RegistryStore + Send + Sync,
    Grp: StoreGroupStore + Send + Sync,
    Cfg: ConfigTreeStore + Send + Sync,
    A: Send + Sync,
    C: ClockSource + Send + Sync,
{
    fn republish<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
    ) -> Pin<Box<dyn Future<Output = Result<(), SettingsRepublishUnavailable>> + Send + 'a>> {
        Box::pin(async move {
            let layout = self
                .state
                .layout(tenant)
                .await
                .map_err(|_refusal| SettingsRepublishUnavailable)?;
            let results = publish_settings_to(&self.state, tenant, &layout, &[store]).await;
            if results
                .iter()
                .any(|result| result.outcome == SettingPublishOutcome::Failed)
            {
                return Err(SettingsRepublishUnavailable);
            }
            Ok(())
        })
    }
}

/// The country the store's published `locale` names, `None` when it names none, or the `503` to
/// answer when its configuration cannot be read.
pub(super) async fn store_country<Cfg: ConfigTreeStore>(
    config_trees: &Cfg,
    tenant_id: TenantId,
    store_id: StoreId,
) -> Result<Option<CountryCode>, Response> {
    match config_trees.load(tenant_id, store_id).await {
        Ok(tree) => Ok(tree.and_then(|tree| published_country(&tree.record))),
        Err(error) => {
            tracing::error!(%error, "a store's country could not be read to give it its new-store values");
            Err(api_error(
                ErrorStatus::Unavailable,
                "the store's configuration could not be read; no value was written",
            ))
        }
    }
}

#[cfg(test)]
mod country_tests {
    //! What the compiled-in country packs give a new store (ADR-0183 decision 2).

    use super::country_setting_values;

    #[test]
    fn every_compiled_in_packs_values_are_settings_the_register_takes() {
        // A renamed or tightened setting fails here, in the build, rather than at a store.
        let register = pos_proto::settings::register();
        let values = country_setting_values(&crate::countries::registry());
        for (country, settings) in &values {
            for (key, value) in settings {
                let setting = register
                    .iter()
                    .find(|setting| setting.key() == *key)
                    .unwrap_or_else(|| {
                        panic!("{country}'s pack names {key}, which the register lacks")
                    });
                assert_eq!(
                    setting.check(value),
                    Ok(()),
                    "{country}'s pack gives {key} {value}, which it does not take"
                );
            }
        }
    }

    #[cfg(feature = "country-vn")]
    #[test]
    fn a_vietnamese_store_starts_asking_a_reason_past_twenty_thousand_dong() {
        let values = country_setting_values(&crate::countries::registry());
        assert_eq!(
            values[&pos_proto::locale::CountryCode::VN].get("shift.variance_reason_minor"),
            Some(&serde_json::json!(20_000)),
            "the owner's figure, 2026-10-29"
        );
    }
}

#[cfg(test)]
mod answer_tests {
    //! Each answer serialises to the bytes the `json!` it replaced did.

    use super::PresetsApplied;

    #[test]
    fn a_preset_answers_what_it_applied_and_its_stores() {
        let answer = PresetsApplied {
            applied: vec!["session.idle_lock_seconds".to_owned()],
            stores: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(answer).expect("json"),
            serde_json::json!({ "applied": ["session.idle_lock_seconds"], "stores": [] })
        );
    }
}
