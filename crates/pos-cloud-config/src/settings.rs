// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Settings written once for many stores
//! ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 3).
//!
//! A setting is a field of a published node, listed in `pos_proto::settings`. The console writes a
//! value at one scope: the tenant, a brand, a country, a store group or one store. Each store then
//! runs the value from the most specific scope that sets one, and the default where none does: the
//! store, then its store groups, then its country, then its brand, then the tenant
//! ([ADR-0318](../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
//! decision 2). This module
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
    /// The tenant, brand, country (its ISO 3166-1 alpha-2 code), store group or store it was written
    /// for.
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
    /// The write lowers a number at `stores` stores, each of which then deletes for good what is older, and
    /// it did not confirm the notice
    /// ([ADR-0374](../../../docs/adr/0374-event-retention-is-a-setting-of-the-register.md) decision 3).
    #[error(
        "this lowers `{setting_key}` at {stores} of the stores it reaches, which is written only with \
         its notice confirmed: confirm it on Settings, which sends notice_confirmed"
    )]
    LoweringUnconfirmed {
        /// The setting.
        setting_key: String,
        /// How many stores would run a smaller number than they run now.
        stores: usize,
    },
    /// A wording text the front end's catalogue does not take (ADR-0273 decisions 4 and 5).
    #[error(transparent)]
    Wording(#[from] crate::wording_check::CatalogueRefusal),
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
            value: confirm.when.as_str(),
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
    /// The country the store's published `locale` names, or `None` when it has published none, so
    /// no country value reaches it (ADR-0318 decision 3).
    pub country_code: Option<CountryCode>,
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
    /// The tenant, brand, country, store group or store that set it.
    pub scope_id: String,
}

/// Which written values reach one store: for each setting, the value of the most specific scope
/// that sets one — the store, then its store groups, then its country, then its brand, then the
/// tenant.
///
/// A value for a setting the register does not have, at a scope the setting does not allow, or that
/// the setting does not take, reaches nobody: [`validate`] refuses it at write time, and this does
/// not trust that a row was written through it. A setting nothing sets is absent from the result,
/// and the store runs its default.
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
            value: value.value.clone(),
            scope: value.scope.known(),
            scope_id: value.scope_id.clone(),
        })
        .map(|resolved| crate::wording_check::merged(resolved, values, placement))
        .collect()
}

/// How specific a value written at `scope` is, whichever store it reaches: 0 for a store, 1 for a
/// store group, 2 for a country, 3 for a brand, 4 for the tenant, and `None` for no scope. The one
/// place the order of ADR-0318 decision 2 is written down.
#[must_use]
pub const fn scope_rank(scope: SettingScope) -> Option<u8> {
    match scope {
        SettingScope::Store => Some(0),
        SettingScope::StoreGroup => Some(1),
        SettingScope::Country => Some(2),
        SettingScope::Brand => Some(3),
        SettingScope::Tenant => Some(4),
        SettingScope::Unspecified => None,
    }
}

/// How specific a value written at `scope` for `scope_id` is to the store at `placement`, as
/// [`scope_rank`] counts it, or `None` when the value does not reach it.
#[must_use]
pub fn rank_at(placement: &StorePlacement, scope: SettingScope, scope_id: &str) -> Option<u8> {
    let reaches = match scope {
        SettingScope::Store => scope_id == placement.store_id,
        SettingScope::StoreGroup => placement
            .store_group_ids
            .iter()
            .any(|group| group == scope_id),
        SettingScope::Country => placement
            .country_code
            .is_some_and(|country| country.as_str() == scope_id),
        SettingScope::Brand => placement.brand_id.as_deref() == Some(scope_id),
        SettingScope::Tenant => scope_id == placement.tenant_id,
        SettingScope::Unspecified => false,
    };
    if reaches { scope_rank(scope) } else { None }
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
mod tests;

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
