// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Settings written once for many stores
//! ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 3).
//!
//! A setting is a field of a published node, listed in `pos_proto::settings`. The console writes a
//! value at one scope: the tenant, a brand, a store group or one store. Each store then runs the
//! value from the most specific scope that sets one, and the default where none does. This module
//! holds the three pure steps between a written value and a store's document, and the store the
//! values live in:
//!
//! 1. [`validate`]: the setting exists, may be written at that scope, and the value is one it takes;
//!    then, for the console's write, [`confirmation`]: a value that needs a recorded confirmation
//!    carries one (ADR-0169 decision 2).
//! 2. [`resolve_for_store`]: which value reaches one store, and from which scope.
//! 3. [`tenant_layer_nodes`]: the nodes those values make on the store's Tenant layer.
//!
//! # Why the Tenant layer
//!
//! A setting may live on a node that a console route also publishes, such as `qr` or `stations`,
//! and every node route writes its node whole onto the Store layer. Written there, a setting would
//! be dropped by the next publish of its node, and would drop that node's other fields in turn. The
//! layers merge object by object at compile time (ADR-0033), so a field on the Tenant layer reaches
//! the store beside the Store layer's fields of the same node. A Store-layer value of the same field
//! still wins, because the Store layer is the more specific.
//!
//! # Two store groups that disagree
//!
//! A store may sit in two groups that set the same setting differently. The value written last wins,
//! and the resolved setting names the group it came from, so the console can show it.

use core::future::Future;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use pos_proto::ids::TenantId;
use pos_proto::locale::CountryCode;
use pos_proto::people::PublishedPermissions;
use pos_proto::settings::{Setting, SettingScope, ValueRefusal, register};
use pos_proto::time::Timestamp;
use pos_proto::wire_enum::Open;

/// The schema of a setting's value: one of the shapes a [`SettingKind`] allows — a `CHOICE`'s
/// token, an `INT`'s whole number, a `BOOL`'s `true` or `false`, a `ULID`'s identifier or `null`, a
/// `ULID_LIST`'s identifiers (ADR-0180 D-T3, ADR-0189), a `RECEIPT_TEMPLATES`' object (ADR-0207), or an `ORDER_TYPES` or `SALE_SOURCES` list (ADR-0260). A schema only;
/// the values themselves stay `serde_json::Value`, and `setting_value_schema_tests` holds every
/// register default to it.
///
/// [`SettingKind`]: pos_proto::settings::SettingKind
#[derive(Debug)]
pub struct SettingValueSchema;

impl utoipa::PartialSchema for SettingValueSchema {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ArrayBuilder, ObjectBuilder, OneOfBuilder, Type};
        OneOfBuilder::new()
            .item(
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .description(Some("A `CHOICE`'s token")),
            )
            .item(
                ObjectBuilder::new()
                    .schema_type(Type::Integer)
                    .description(Some("An `INT`'s whole number")),
            )
            .item(
                ObjectBuilder::new()
                    .schema_type(Type::Boolean)
                    .description(Some("A `BOOL`")),
            )
            .item(
                ObjectBuilder::new()
                    .schema_type(Type::Null)
                    .description(Some("A `ULID` setting's none")),
            )
            .item(
                ArrayBuilder::new()
                    .items(ObjectBuilder::new().schema_type(Type::String))
                    .description(Some("A `ULID_LIST`'s identifiers")),
            )
            .item(
                ObjectBuilder::new()
                    .schema_type(Type::Object)
                    .description(Some(
                        "A `RECEIPT_TEMPLATES`' base and per-channel templates",
                    )),
            )
            .item(
                ArrayBuilder::new()
                    .items(ObjectBuilder::new().schema_type(Type::Object))
                    .description(Some(
                        "An `ORDER_TYPES` or `SALE_SOURCES` list of entries (ADR-0260)",
                    )),
            )
            .description(Some("A setting's value, in the shape its kind gives it"))
            .into()
    }
}

impl utoipa::ToSchema for SettingValueSchema {}

/// One value written at one scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[schema(as = StoredSettingValue)]
pub struct SettingValue {
    /// The setting's key, `node.field`.
    pub setting_key: String,
    /// The scope the value was written at.
    pub scope: Open<SettingScope>,
    /// The tenant, brand, store group or store it was written for.
    pub scope_id: String,
    /// The value, as the node carries it.
    #[schema(value_type = SettingValueSchema)]
    pub value: serde_json::Value,
    /// When it was written. Decides between two store groups that disagree.
    pub update_time: Timestamp,
    /// The country whose pack gave the value
    /// ([ADR-0183](../../../docs/adr/0183-a-country-pack-seeds-a-new-stores-settings.md)), so the
    /// console can say so rather than show it as set by hand. Absent for a value a person wrote,
    /// and for the register's preset; a person's later write of the setting leaves it absent. Left
    /// off the wire while absent, so a value stored before it loads with none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, nullable = false, example = "VN")]
    pub pack_country_code: Option<CountryCode>,
}

/// Why a value cannot be written.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SettingRefusal {
    /// The register has no setting with this key.
    #[error("there is no setting `{0}`")]
    UnknownSetting(String),
    /// The setting cannot be written at this scope.
    #[error("`{setting_key}` cannot be set at {scope}")]
    ScopeNotAllowed {
        /// The setting.
        setting_key: String,
        /// The scope it was written at.
        scope: String,
    },
    /// The value is not one the setting takes.
    #[error("`{setting_key}` takes {allowed}: {refusal}")]
    ValueNotAllowed {
        /// The setting.
        setting_key: String,
        /// What it takes, for the refusal's message.
        allowed: String,
        /// What is wrong with the value, which decides the reason the refusal names.
        refusal: ValueRefusal,
    },
    /// A setting written only through its own route, never as a plain setting:
    /// `package.chosen_version_id`, the store's own choice (ADR-0189 decision 2), and
    /// `permissions.enforced`, moved and paused per store (ADR-0272 decision 2).
    #[error("`{setting_key}` is written with {route}")]
    WrittenThroughItsRoute {
        /// The setting.
        setting_key: String,
        /// The route that writes it.
        route: &'static str,
    },
    /// A broader scope that reaches a store this value would reach locks the store's package, so
    /// no narrower `package` value may loosen it (ADR-0189 decision 2).
    #[error(
        "`{setting_key}` cannot be set here: a broader scope locks the package of store {store_id}"
    )]
    LockedAbove {
        /// The setting.
        setting_key: String,
        /// One store the lock holds.
        store_id: String,
    },
    /// An identifier names no published version of the tenant's packages.
    #[error("`{setting_key}` names {package_version_id}, which is not a published package version")]
    UnknownVersion {
        /// The setting.
        setting_key: String,
        /// The identifier.
        package_version_id: String,
    },
    /// A receipt template names a translation key the tenant's grid does not hold with an `en`
    /// value ([ADR-0207](../../../docs/adr/0207-a-receipt-is-a-structured-template-per-store-and-channel.md)
    /// decision 3).
    #[error(
        "`{setting_key}` names {translation_key}, which the translation grid has no `en` value for"
    )]
    UnknownTranslationKey {
        /// The setting.
        setting_key: String,
        /// The key.
        translation_key: String,
    },
    /// A receipt template turns off a section a country's law requires (ADR-0207 decision 3).
    #[error("`{setting_key}` turns off {section}, which {country_code} requires on a receipt")]
    SectionRequired {
        /// The setting.
        setting_key: String,
        /// The section.
        section: pos_proto::receipt::ReceiptSection,
        /// The country that requires it.
        country_code: CountryCode,
    },
    /// A value the law of the country of a store the write reaches forbids
    /// ([ADR-0223](../../../docs/adr/0223-a-weighed-item-is-priced-by-its-weight.md) decision 3).
    #[error("`{setting_key}` cannot take this value in {country_code}, store {store_id}'s country")]
    ForbiddenByCountry {
        /// The setting.
        setting_key: String,
        /// The country whose law forbids it.
        country_code: CountryCode,
        /// One store the write reaches in that country.
        store_id: String,
    },
    /// A value past the legal limit of the country of a store the write reaches
    /// ([ADR-0229](../../../docs/adr/0229-the-e-invoice-issue-moment-is-a-schedule.md) decision 2).
    #[error(
        "`{setting_key}` is past the legal limit in {country_code}, store {store_id}'s country"
    )]
    BeyondCountryLimit {
        /// The setting.
        setting_key: String,
        /// The country whose law sets the limit.
        country_code: CountryCode,
        /// One store the write reaches in that country.
        store_id: String,
    },
    /// The value is written only with a recorded confirmation, and the write did not confirm its
    /// notice ([ADR-0169](../../../docs/adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)
    /// decision 2).
    #[error(
        "`{setting_key}` is set to {value} only with its notice confirmed: confirm it on Settings, \
         which sends notice_confirmed"
    )]
    ConfirmationRequired {
        /// The setting.
        setting_key: String,
        /// The value that needs confirming.
        value: &'static str,
    },
    /// A wording text overrides a key its front end's catalogue does not have
    /// ([ADR-0273](../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)
    /// decision 4).
    #[error(
        "`{setting_key}` overrides {key} in {language}, which the catalogue has no message for"
    )]
    UnknownMessageKey {
        /// The setting.
        setting_key: String,
        /// The language.
        language: String,
        /// The key.
        key: String,
    },
    /// A wording text does not use exactly its English message's arguments (ADR-0273 decision 4).
    #[error(
        "`{setting_key}` overrides {key} in {language} without exactly the arguments its English \
         message uses ({arguments})"
    )]
    ArgumentsChanged {
        /// The setting.
        setting_key: String,
        /// The language.
        language: String,
        /// The key.
        key: String,
        /// The English message's arguments, comma-separated.
        arguments: String,
    },
    /// A wording text overrides a key that is never overridden (ADR-0273 decision 5).
    #[error("`{setting_key}` overrides {key}, which cannot be overridden")]
    MessageKeyFixed {
        /// The setting.
        setting_key: String,
        /// The key.
        key: String,
    },
    /// An order-types or sale-sources list drops a token the same scope's list held: a type or a
    /// source is deactivated, never removed
    /// ([ADR-0260](../../../docs/adr/0260-order-types-and-sale-sources-are-published-lists.md)
    /// decision 3).
    #[error("`{setting_key}` drops {token}: set it inactive instead, since an order may record it")]
    TokenDropped {
        /// The setting.
        setting_key: String,
        /// The first token dropped.
        token: String,
    },
}

/// Whether writing `value` where `before` was held drops a token of an order-types or a
/// sale-sources list (ADR-0260 decision 3). Any other setting, and a first write, drops none.
///
/// # Errors
///
/// [`SettingRefusal::TokenDropped`] naming the first token `before` held and `value` does not.
pub fn keeps_tokens(
    setting: &Setting,
    before: Option<&serde_json::Value>,
    value: &serde_json::Value,
) -> Result<(), SettingRefusal> {
    use pos_proto::settings::SettingShape;
    let field = match setting.shape {
        SettingShape::OrderTypes => "order_type",
        SettingShape::SaleSources => "source",
        _ => return Ok(()),
    };
    let Some(before) = before else {
        return Ok(());
    };
    let kept = pos_proto::order_channels::tokens_of(value, field);
    match pos_proto::order_channels::tokens_of(before, field)
        .into_iter()
        .find(|token| !kept.contains(token))
    {
        Some(token) => Err(SettingRefusal::TokenDropped {
            setting_key: setting.key(),
            token,
        }),
        None => Ok(()),
    }
}

/// The notice a write of `value` confirms, which its audit entry records beside the value.
///
/// `Ok(None)` for a value that needs no confirmation, whatever `notice_confirmed` says: clearing a
/// setting, and writing any value its `confirm` does not name, confirm nothing.
///
/// # Errors
///
/// [`SettingRefusal::ConfirmationRequired`] for the value the setting's `confirm` names, written
/// without `notice_confirmed`, at any scope.
pub fn confirmation(
    setting: &Setting,
    value: &serde_json::Value,
    notice_confirmed: bool,
) -> Result<Option<&'static str>, SettingRefusal> {
    let Some(confirm) = setting.confirm.filter(|_| setting.needs_confirming(value)) else {
        return Ok(None);
    };
    if notice_confirmed {
        Ok(Some(confirm.notice))
    } else {
        Err(SettingRefusal::ConfirmationRequired {
            setting_key: setting.key(),
            value: confirm.value,
        })
    }
}

/// Checks a value before it is stored, and returns the setting it is for.
///
/// # Errors
///
/// [`SettingRefusal`] for a key the register does not have, a scope the setting cannot be written
/// at, or a value it does not take.
pub fn validate(
    setting_key: &str,
    scope: SettingScope,
    value: &serde_json::Value,
) -> Result<Setting, SettingRefusal> {
    let setting = register()
        .into_iter()
        .find(|setting| setting.key() == setting_key)
        .ok_or_else(|| SettingRefusal::UnknownSetting(setting_key.to_owned()))?;
    if !setting.scopes.contains(&scope) {
        return Err(SettingRefusal::ScopeNotAllowed {
            setting_key: setting_key.to_owned(),
            scope: scope.to_string(),
        });
    }
    // The register's own rule, so the console's write and the resolve below cannot disagree about
    // which values a setting takes.
    if let Err(refusal) = setting.check(value) {
        return Err(SettingRefusal::ValueNotAllowed {
            setting_key: setting_key.to_owned(),
            allowed: setting.takes(),
            refusal,
        });
    }
    Ok(setting)
}

/// Where one store sits, which decides the values that reach it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorePlacement {
    /// The tenant the store belongs to.
    pub tenant_id: String,
    /// The store's brand, if it has one.
    pub brand_id: Option<String>,
    /// The active store groups the store is a member of. An archived group's values reach nobody.
    pub store_group_ids: Vec<String>,
    /// The store.
    pub store_id: String,
}

/// The value one setting resolves to for one store, and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSetting {
    /// The node the value travels in.
    pub node: &'static str,
    /// The field on that node.
    pub field: &'static str,
    /// The value.
    pub value: serde_json::Value,
    /// The scope that set it.
    pub scope: SettingScope,
    /// The tenant, brand, store group or store that set it.
    pub scope_id: String,
}

/// Which written values reach one store: for each setting, the value of the most specific scope
/// that sets one — the store, then its store groups, then its brand, then the tenant.
///
/// A value for a setting the register does not have, at a scope the setting does not allow, or that
/// the setting does not take, reaches nobody: [`validate`] refuses it at write time, and this does
/// not trust that a row was written through it. A setting nothing sets is absent from the result,
/// and the store runs its default. A wording setting is merged per language and key across every
/// scope that reaches the store (ADR-0273 decision 2), reported at its most specific scope.
#[must_use]
pub fn resolve_for_store(
    values: &[SettingValue],
    placement: &StorePlacement,
) -> Vec<ResolvedSetting> {
    let rank = |scope: SettingScope, scope_id: &str| rank_at(placement, scope, scope_id);
    // A package lock at a broad scope holds every narrower `package` value back (ADR-0189
    // decision 2).
    let lock = crate::package_pin::broadest_lock(values, placement);

    let mut chosen: BTreeMap<String, (u8, &SettingValue, Setting)> = BTreeMap::new();
    // A wording setting is merged per language and key rather than taken whole (ADR-0273
    // decision 2): every value that reaches the store, kept here and folded below.
    let mut wording: BTreeMap<String, Vec<(u8, &SettingValue)>> = BTreeMap::new();
    for value in values {
        let scope = value.scope.known();
        let Some(rank) = rank(scope, &value.scope_id) else {
            continue;
        };
        if crate::package_pin::is_package_key(&value.setting_key)
            && lock.is_some_and(|locked_at| rank < locked_at)
        {
            continue;
        }
        let Ok(setting) = validate(&value.setting_key, scope, &value.value) else {
            continue;
        };
        if setting.shape == pos_proto::settings::SettingShape::Wording {
            wording
                .entry(value.setting_key.clone())
                .or_default()
                .push((rank, value));
        }
        // A more specific scope wins. At one rank, which only two store groups can share, the value
        // written later wins, and the lower id breaks an exact tie so the answer never depends on
        // the order the rows were read in.
        let wins = chosen
            .get(&value.setting_key)
            .is_none_or(|(held_rank, held, _)| {
                rank < *held_rank
                    || (rank == *held_rank
                        && (value.update_time > held.update_time
                            || (value.update_time == held.update_time
                                && value.scope_id < held.scope_id)))
            });
        if wins {
            chosen.insert(value.setting_key.clone(), (rank, value, setting));
        }
    }

    chosen
        .into_values()
        .map(|(_, value, setting)| ResolvedSetting {
            node: setting.node,
            field: setting.field,
            value: wording
                .remove(&value.setting_key)
                .map_or_else(|| value.value.clone(), merged_wording),
            scope: value.scope.known(),
            scope_id: value.scope_id.clone(),
        })
        .collect()
}

/// The texts a store runs from the wording values that reach it: broadest first, so for each
/// language and key the most specific scope's text is the one kept. At one rank the value written
/// later wins, and the lower id breaks an exact tie, as for any other setting.
fn merged_wording(mut reaching: Vec<(u8, &SettingValue)>) -> serde_json::Value {
    reaching.sort_by(|(rank, value), (other_rank, other)| {
        other_rank
            .cmp(rank)
            .then(value.update_time.cmp(&other.update_time))
            .then(other.scope_id.cmp(&value.scope_id))
    });
    let merged = pos_proto::wording::merge(reaching.iter().map(|(_, value)| &value.value));
    serde_json::to_value(merged)
        .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()))
}

/// How specific a value written at `scope` for `scope_id` is to the store at `placement`: 0 for the
/// store, 1 for one of its store groups, 2 for its brand, 3 for its tenant, and `None` when the value
/// does not reach it.
#[must_use]
pub fn rank_at(placement: &StorePlacement, scope: SettingScope, scope_id: &str) -> Option<u8> {
    match scope {
        SettingScope::Store => (scope_id == placement.store_id).then_some(0),
        SettingScope::StoreGroup => placement
            .store_group_ids
            .iter()
            .any(|group| group == scope_id)
            .then_some(1),
        SettingScope::Brand => (placement.brand_id.as_deref() == Some(scope_id)).then_some(2),
        SettingScope::Tenant => (scope_id == placement.tenant_id).then_some(3),
        SettingScope::Unspecified => None,
    }
}

/// The settings nodes to write onto one store's Tenant layer, given what that layer holds now.
///
/// For each node the register has a setting on, the node as the layer holds it, with every
/// registered field taken out and the resolved ones put back. The node's other fields stay: the
/// layer may carry a node written by hand at the tenant level, and settings own only their fields.
/// A node is returned when it has a field to carry or when the layer held it before, so a setting
/// somebody cleared is cleared on the store too; a node that never held a setting is not created
/// empty.
#[must_use]
pub fn tenant_layer_nodes(
    tenant_layer: &serde_json::Value,
    resolved: &[ResolvedSetting],
) -> Vec<(String, serde_json::Value)> {
    let register = register();
    let nodes: BTreeSet<&'static str> = register.iter().map(|setting| setting.node).collect();
    let mut out = Vec::new();
    for node in nodes {
        let held = tenant_layer.get(node);
        let mut fields = held
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();
        for setting in register.iter().filter(|setting| setting.node == node) {
            fields.remove(setting.field);
        }
        for resolved in resolved.iter().filter(|resolved| resolved.node == node) {
            fields.insert(resolved.field.to_owned(), resolved.value.clone());
        }
        if held.is_some() || !fields.is_empty() {
            out.push((node.to_owned(), serde_json::Value::Object(fields)));
        }
    }
    out
}

/// Whether writing `nodes` onto a store's Tenant layer leaves the store a `permissions` node with no
/// people node on its Store layer: `permissions.enforced` alone, which the merge delivers with no
/// `staff` key.
///
/// An edge from 0.14.1 on reads such a node as the switch alone and keeps its roster. An older edge
/// reads the missing list as nobody and empties its roster, so a publish counts these stores, and
/// says how many, never which.
#[must_use]
pub fn switch_without_people(
    nodes: &[(String, serde_json::Value)],
    store_layer: &serde_json::Value,
) -> bool {
    nodes
        .iter()
        .any(|(node, _)| node == PublishedPermissions::NODE)
        && store_layer.get(PublishedPermissions::NODE).is_none()
}

/// Persists and reads a tenant's setting values.
///
/// Every method is tenant-scoped; the `store-postgres` impl is RLS-isolated by tenant like every
/// other cloud table. A value is keyed by its setting, its scope and its scope id, so writing one
/// again replaces it. Nothing cites a value by id, so a value nobody wants any more is deleted.
pub trait SettingsStore {
    /// Every value a tenant has written, in key, scope and scope-id order.
    fn list(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<SettingValue>, SettingsStoreError>> + Send;

    /// Writes a value, replacing the one at the same setting, scope and scope id.
    fn put(
        &self,
        tenant_id: TenantId,
        value: &SettingValue,
    ) -> impl Future<Output = Result<(), SettingsStoreError>> + Send;

    /// Removes the value at one setting, scope and scope id. Removing one that is not there is not
    /// an error; the answer says whether there was one.
    fn delete(
        &self,
        tenant_id: TenantId,
        setting_key: &str,
        scope: SettingScope,
        scope_id: &str,
    ) -> impl Future<Output = Result<bool, SettingsStoreError>> + Send;
}

/// A failure of the settings store itself: the database is unreachable, or a stored row could not
/// be decoded.
#[derive(Debug, thiserror::Error)]
#[error("the settings store failed: {0}")]
pub struct SettingsStoreError(String);

impl SettingsStoreError {
    /// Wraps a message, for the server's log.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use pos_proto::ids::TenantId;
    use pos_proto::settings::{Confirm, Setting, SettingScope, SettingShape};
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;
    use serde_json::json;

    use super::{
        SettingRefusal, SettingValue, SettingsStore, SettingsStoreError, StorePlacement,
        confirmation, keeps_tokens, resolve_for_store, switch_without_people, tenant_layer_nodes,
        validate,
    };

    /// ADR-0260 decision 3: a scope's list never drops a token it held; deactivating is the way.
    #[test]
    fn an_order_types_list_keeps_every_token_its_scope_held() {
        let key = "order_channels.order_types";
        let before = json!([
            { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN" },
            { "order_type": "ORDER_TYPE_PICKUP", "base_order_type": "ORDER_TYPE_TAKEAWAY",
              "names": { "en": "Pick-up" } }
        ]);
        let setting = validate(key, SettingScope::Store, &before).expect("a sound list");
        assert_eq!(
            keeps_tokens(&setting, None, &before),
            Ok(()),
            "a first write"
        );
        let deactivated = json!([
            { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN" },
            { "order_type": "ORDER_TYPE_PICKUP", "base_order_type": "ORDER_TYPE_TAKEAWAY",
              "names": { "en": "Pick-up" }, "active": false }
        ]);
        assert_eq!(keeps_tokens(&setting, Some(&before), &deactivated), Ok(()));
        let dropped = json!([
            { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN" }
        ]);
        assert_eq!(
            keeps_tokens(&setting, Some(&before), &dropped),
            Err(SettingRefusal::TokenDropped {
                setting_key: key.to_owned(),
                token: "ORDER_TYPE_PICKUP".to_owned(),
            })
        );
        let other = validate(
            "shift.no_shift_selling",
            SettingScope::Store,
            &json!(REFUSE),
        )
        .expect("a choice");
        assert_eq!(
            keeps_tokens(&other, Some(&json!(ALLOW)), &json!(REFUSE)),
            Ok(())
        );
    }

    /// ADR-0273 decision 2: wording is merged per language and key, the narrowest scope winning.
    #[test]
    fn wording_is_merged_per_language_and_key() {
        let write = |scope: SettingScope, scope_id: &str, texts: serde_json::Value| SettingValue {
            setting_key: "wording.till".to_owned(),
            scope: Open::from_known(scope),
            scope_id: scope_id.to_owned(),
            value: texts,
            update_time: at(1),
            pack_country_code: None,
        };
        let values = [
            write(
                SettingScope::Tenant,
                "tenant",
                json!({ "ja": { "pay.total": "合計", "pay.change": "お釣り" } }),
            ),
            write(
                SettingScope::Store,
                "store",
                json!({ "ja": { "pay.total": "お会計" } }),
            ),
        ];
        let resolved = resolve_for_store(&values, &placement());
        assert_eq!(resolved.len(), 1);
        assert_eq!(
            resolved[0].value,
            json!({ "ja": { "pay.change": "お釣り", "pay.total": "お会計" } })
        );
        assert_eq!(resolved[0].scope, SettingScope::Store);
    }

    const KEY: &str = "shift.no_shift_selling";
    const REFUSE: &str = "NO_SHIFT_SELLING_REFUSE";
    const ALLOW: &str = "NO_SHIFT_SELLING_ALLOW";

    fn at(milliseconds: i64) -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(milliseconds).expect("a valid instant")
    }

    fn value(scope: SettingScope, scope_id: &str, token: &str, written: i64) -> SettingValue {
        SettingValue {
            setting_key: KEY.to_owned(),
            scope: Open::from_known(scope),
            scope_id: scope_id.to_owned(),
            value: json!(token),
            update_time: at(written),
            pack_country_code: None,
        }
    }

    fn placement() -> StorePlacement {
        StorePlacement {
            tenant_id: "tenant".to_owned(),
            brand_id: Some("brand".to_owned()),
            store_group_ids: vec!["north".to_owned(), "south".to_owned()],
            store_id: "store".to_owned(),
        }
    }

    fn resolved_token(values: &[SettingValue]) -> Option<(String, SettingScope, String)> {
        let resolved = resolve_for_store(values, &placement());
        let only = resolved.first()?;
        Some((
            only.value.as_str()?.to_owned(),
            only.scope,
            only.scope_id.clone(),
        ))
    }

    /// A setting whose `OWNER_ONE_PERSON` needs confirming, built here so the tests do not wait for
    /// the register's first such entry.
    fn drawer_owner() -> Setting {
        Setting {
            node: "example",
            field: "drawer_owner",
            shape: SettingShape::Choice {
                values: vec!["OWNER_SHARED", "OWNER_ONE_PERSON"],
                default: "OWNER_SHARED",
                preset: None,
            },
            scopes: &[SettingScope::Tenant, SettingScope::Store],
            since: "0.15.0",
            confirm: Some(Confirm {
                value: "OWNER_ONE_PERSON",
                notice: "settings.item.example.drawer_owner.confirm",
            }),
            summary: "Whose a drawer is.",
        }
    }

    #[test]
    fn the_value_that_needs_confirming_is_refused_unless_its_notice_is_confirmed() {
        assert_eq!(
            confirmation(&drawer_owner(), &json!("OWNER_ONE_PERSON"), false),
            Err(SettingRefusal::ConfirmationRequired {
                setting_key: "example.drawer_owner".to_owned(),
                value: "OWNER_ONE_PERSON",
            })
        );
        assert_eq!(
            confirmation(&drawer_owner(), &json!("OWNER_ONE_PERSON"), true),
            Ok(Some("settings.item.example.drawer_owner.confirm"))
        );
    }

    #[test]
    fn any_other_value_confirms_nothing_whatever_the_write_says() {
        for notice_confirmed in [false, true] {
            assert_eq!(
                confirmation(&drawer_owner(), &json!("OWNER_SHARED"), notice_confirmed),
                Ok(None)
            );
        }
        let register_entry = validate(KEY, SettingScope::Store, &json!(REFUSE)).expect("a value");
        assert_eq!(
            confirmation(&register_entry, &json!(REFUSE), true),
            Ok(None)
        );
    }

    #[test]
    fn a_value_is_checked_against_the_register() {
        assert!(validate(KEY, SettingScope::Store, &json!(REFUSE)).is_ok());
        assert_eq!(
            validate("shift.no_such_thing", SettingScope::Store, &json!(REFUSE)),
            Err(SettingRefusal::UnknownSetting(
                "shift.no_such_thing".to_owned()
            ))
        );
        assert!(matches!(
            validate(KEY, SettingScope::Store, &json!("NO_SHIFT_SELLING_LATER")),
            Err(SettingRefusal::ValueNotAllowed { .. })
        ));
        assert!(matches!(
            validate(KEY, SettingScope::Store, &json!(true)),
            Err(SettingRefusal::ValueNotAllowed { .. })
        ));
        assert!(matches!(
            validate(KEY, SettingScope::Unspecified, &json!(REFUSE)),
            Err(SettingRefusal::ScopeNotAllowed { .. })
        ));
    }

    #[test]
    fn the_most_specific_scope_wins() {
        let tenant = value(SettingScope::Tenant, "tenant", ALLOW, 1);
        let brand = value(SettingScope::Brand, "brand", REFUSE, 2);
        let group = value(SettingScope::StoreGroup, "north", ALLOW, 3);
        let store = value(SettingScope::Store, "store", REFUSE, 4);

        assert_eq!(
            resolved_token(std::slice::from_ref(&tenant)),
            Some((ALLOW.to_owned(), SettingScope::Tenant, "tenant".to_owned()))
        );
        assert_eq!(
            resolved_token(&[tenant.clone(), brand.clone()]),
            Some((REFUSE.to_owned(), SettingScope::Brand, "brand".to_owned()))
        );
        assert_eq!(
            resolved_token(&[tenant.clone(), brand.clone(), group.clone()]),
            Some((
                ALLOW.to_owned(),
                SettingScope::StoreGroup,
                "north".to_owned()
            ))
        );
        // The order values are listed in does not matter.
        assert_eq!(
            resolved_token(&[store, group, brand, tenant]),
            Some((REFUSE.to_owned(), SettingScope::Store, "store".to_owned()))
        );
    }

    #[test]
    fn of_two_groups_that_disagree_the_value_written_last_wins() {
        let north = value(SettingScope::StoreGroup, "north", REFUSE, 10);
        let south = value(SettingScope::StoreGroup, "south", ALLOW, 20);
        assert_eq!(
            resolved_token(&[north.clone(), south.clone()]),
            Some((
                ALLOW.to_owned(),
                SettingScope::StoreGroup,
                "south".to_owned()
            ))
        );
        assert_eq!(
            resolved_token(&[south, north]),
            Some((
                ALLOW.to_owned(),
                SettingScope::StoreGroup,
                "south".to_owned()
            ))
        );
    }

    #[test]
    fn a_value_for_another_store_brand_group_or_tenant_does_not_reach_this_one() {
        let others = [
            value(SettingScope::Store, "another store", REFUSE, 1),
            value(SettingScope::StoreGroup, "west", REFUSE, 1),
            value(SettingScope::Brand, "another brand", REFUSE, 1),
            value(SettingScope::Tenant, "another tenant", REFUSE, 1),
        ];
        assert_eq!(resolved_token(&others), None, "the store runs its default");
    }

    #[test]
    fn a_row_the_register_would_refuse_reaches_nobody() {
        let unknown = SettingValue {
            setting_key: "shift.no_such_thing".to_owned(),
            ..value(SettingScope::Store, "store", REFUSE, 1)
        };
        let bad_value = value(SettingScope::Store, "store", "NO_SHIFT_SELLING_LATER", 1);
        let unknown_scope = SettingValue {
            scope: Open::parse("SETTING_SCOPE_PLANET"),
            ..value(SettingScope::Store, "store", REFUSE, 1)
        };
        assert_eq!(resolved_token(&[unknown, bad_value, unknown_scope]), None);
    }

    #[test]
    fn the_tenant_layer_gains_a_setting_and_keeps_what_else_it_holds() {
        let layer = json!({ "shift": { "a_field_written_by_hand": 7 }, "menu": { "kept": true } });
        let resolved = resolve_for_store(
            &[value(SettingScope::Brand, "brand", REFUSE, 1)],
            &placement(),
        );
        let nodes = tenant_layer_nodes(&layer, &resolved);
        assert_eq!(
            nodes,
            vec![(
                "shift".to_owned(),
                json!({ "a_field_written_by_hand": 7, "no_shift_selling": REFUSE })
            )],
            "only the settings nodes are written; `menu` is not touched"
        );
    }

    #[test]
    fn the_permissions_switch_is_counted_where_no_people_node_sits_beside_it() {
        let switch = vec![("permissions".to_owned(), json!({ "enforced": true }))];
        let people = json!({ "permissions": { "staff": [] } });
        assert!(switch_without_people(&switch, &json!({})));
        assert!(switch_without_people(&switch, &serde_json::Value::Null));
        assert!(
            !switch_without_people(&switch, &people),
            "a people node is beside it"
        );
        // A switch somebody cleared still leaves the node, empty, so it still counts.
        let cleared = vec![("permissions".to_owned(), json!({}))];
        assert!(switch_without_people(&cleared, &json!({})));
        // A publish that writes no permissions node leaves nothing to count.
        let shift = vec![("shift".to_owned(), json!({ "no_shift_selling": REFUSE }))];
        assert!(!switch_without_people(&shift, &json!({})));
    }

    #[test]
    fn a_cleared_setting_is_cleared_on_the_tenant_layer() {
        let layer = json!({ "shift": { "no_shift_selling": REFUSE } });
        assert_eq!(
            tenant_layer_nodes(&layer, &[]),
            vec![("shift".to_owned(), json!({}))],
            "an empty node reads as the defaults at the edge"
        );
    }

    #[test]
    fn a_node_nothing_sets_is_not_created() {
        assert!(tenant_layer_nodes(&json!({}), &[]).is_empty());
        assert!(tenant_layer_nodes(&serde_json::Value::Null, &[]).is_empty());
    }

    /// An in-memory `SettingsStore`, pinning the seam's contract for the real adapter: a write
    /// replaces the value at its key, a delete of an absent value is no error, and one tenant never
    /// sees another's values.
    #[derive(Default)]
    struct FakeSettings {
        rows: Mutex<Vec<(TenantId, SettingValue)>>,
    }

    fn same_slot(a: &SettingValue, b: &SettingValue) -> bool {
        a.setting_key == b.setting_key && a.scope == b.scope && a.scope_id == b.scope_id
    }

    impl SettingsStore for FakeSettings {
        async fn list(&self, tenant_id: TenantId) -> Result<Vec<SettingValue>, SettingsStoreError> {
            let rows = self.rows.lock().expect("lock");
            let mut mine: Vec<SettingValue> = rows
                .iter()
                .filter(|(owner, _)| *owner == tenant_id)
                .map(|(_, value)| value.clone())
                .collect();
            mine.sort_by(|a, b| {
                (&a.setting_key, a.scope.as_wire(), &a.scope_id).cmp(&(
                    &b.setting_key,
                    b.scope.as_wire(),
                    &b.scope_id,
                ))
            });
            Ok(mine)
        }

        async fn put(
            &self,
            tenant_id: TenantId,
            value: &SettingValue,
        ) -> Result<(), SettingsStoreError> {
            let mut rows = self.rows.lock().expect("lock");
            rows.retain(|(owner, held)| !(*owner == tenant_id && same_slot(held, value)));
            rows.push((tenant_id, value.clone()));
            Ok(())
        }

        async fn delete(
            &self,
            tenant_id: TenantId,
            setting_key: &str,
            scope: SettingScope,
            scope_id: &str,
        ) -> Result<bool, SettingsStoreError> {
            let mut rows = self.rows.lock().expect("lock");
            let before = rows.len();
            rows.retain(|(owner, held)| {
                !(*owner == tenant_id
                    && held.setting_key == setting_key
                    && held.scope.known() == scope
                    && held.scope_id == scope_id)
            });
            Ok(rows.len() < before)
        }
    }

    #[test]
    fn a_written_value_replaces_the_last_at_its_scope_and_stays_with_its_tenant() {
        pos_fakes::executor::run_ready(async {
            let store = FakeSettings::default();
            let tenant = TenantId::new(Ulid::from_u128(1));
            let other = TenantId::new(Ulid::from_u128(2));
            store
                .put(tenant, &value(SettingScope::Store, "store", REFUSE, 1))
                .await
                .expect("put");
            store
                .put(tenant, &value(SettingScope::Store, "store", ALLOW, 2))
                .await
                .expect("put again");
            let listed = store.list(tenant).await.expect("list");
            assert_eq!(listed.len(), 1, "the second write replaced the first");
            assert_eq!(
                listed.first().map(|held| held.value.clone()),
                Some(json!(ALLOW))
            );
            assert!(store.list(other).await.expect("list").is_empty());

            assert!(
                store
                    .delete(tenant, KEY, SettingScope::Store, "store")
                    .await
                    .expect("delete")
            );
            assert!(
                !store
                    .delete(tenant, KEY, SettingScope::Store, "store")
                    .await
                    .expect("delete again"),
                "deleting what is not there is no error"
            );
        });
    }
}

#[cfg(test)]
mod setting_value_schema_tests {
    //! Every value the register can answer fits [`SettingValueSchema`].

    use utoipa::PartialSchema as _;

    use super::SettingValueSchema;

    #[test]
    fn every_default_and_preset_is_one_of_the_shapes() {
        let schema = serde_json::to_value(SettingValueSchema::schema()).expect("schema");
        let shapes: Vec<&str> = schema["oneOf"]
            .as_array()
            .expect("a oneOf")
            .iter()
            .filter_map(|shape| shape["type"].as_str())
            .collect();
        assert_eq!(
            shapes,
            [
                "string", "integer", "boolean", "null", "array", "object", "array"
            ],
            "the ULID_LIST's strings, and ADR-0260's lists of entries"
        );
        for setting in pos_proto::settings::register() {
            let values = std::iter::once(setting.default_value()).chain(setting.preset_value());
            for value in values {
                let shape = match value {
                    serde_json::Value::String(_) => "string",
                    serde_json::Value::Number(ref n) if n.is_i64() => "integer",
                    serde_json::Value::Bool(_) => "boolean",
                    serde_json::Value::Null => "null",
                    serde_json::Value::Array(_) => "array",
                    serde_json::Value::Object(_) => "object",
                    serde_json::Value::Number(_) => "none",
                };
                assert!(
                    shapes.contains(&shape),
                    "{}: {value} fits no shape",
                    setting.key()
                );
            }
        }
    }
}
