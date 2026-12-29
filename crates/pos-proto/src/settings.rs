// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register of settings: every value a store may run differently
//! ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 9).
//!
//! A setting is a typed field on a published node, and its default is what the edge did before the
//! field existed. [`register`] names each setting once: its node and field, the shape of its value
//! ([`SettingShape`] — one of a list of tokens, a whole number between two bounds, or on and off),
//! its default, where it may be written, and the first release that honours it. Two committed files
//! are rendered from that list:
//!
//! - `docs/snapshots/settings.txt`, one fact per line. `cargo xtask snapshot` diffs it against the
//!   base branch, so a setting, one of its values or one of its scopes cannot disappear unseen.
//! - `docs/configuration.md`, the register an operator reads.
//!
//! [`Setting::check`] is the one rule for whether a value is one a setting takes. The cloud applies
//! it when a value is written and again when it resolves what reaches a store, so a value outside a
//! setting's bounds is neither stored nor sent to a store from the console.
//!
//! A test reads every value of every setting back through its node's own type, so the register
//! cannot offer a value or claim a default that the edge does not have.

use crate::wire_enum;
use crate::wire_enum::WireEnum;

mod config_history_nodes;
mod correction_nodes;
mod discount_nodes;
mod einvoice_nodes;
mod guest_nodes;
mod kitchen_nodes;
mod legal_nodes;
mod locale_nodes;
mod menu_screen_nodes;
mod nodes;
mod people_nodes;
mod print_nodes;
mod recipient_nodes;
mod retention_nodes;
mod store_lan_nodes;
mod wording_nodes;

/// The settings on the `order_channels` node (ADR-0260), in the register's order.
fn order_channel_settings() -> Vec<Setting> {
    use crate::order_channels::PublishedOrderChannels;
    vec![
        Setting {
            node: PublishedOrderChannels::NODE,
            field: "order_types",
            shape: SettingShape::OrderTypes,
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The order types the till offers and the reports name, each mapped onto a \
                      base kind (dine-in, takeaway, delivery) that alone sets the order's sales \
                      channel, price and tax. HQ adds types such as pick-up or catering, names \
                      them in English and Vietnamese, marks one the default, and lets QR, API or \
                      app orders of a type's base kind take it. A type is deactivated, never \
                      removed: a write that drops a token this scope held is refused.",
        },
        Setting {
            node: PublishedOrderChannels::NODE,
            field: "sources",
            shape: SettingShape::SaleSources,
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The sale sources beyond the built-ins (the till, QR, API, a kiosk and each \
                      delivery app by its connection), such as a hotline or a website, which the \
                      till may record on an order it opens; listing a built-in renames it. A \
                      source is deactivated, never removed.",
        },
    ]
}

/// Where the rendered snapshot is committed, relative to the repository root.
pub const SNAPSHOT_PATH: &str = "docs/snapshots/settings.txt";

/// Where the rendered register is committed, relative to the repository root.
pub const DOC_PATH: &str = "docs/configuration.md";

wire_enum! {
    /// Where a setting may be written (ADR-0160 decision 3).
    SettingScope, prefix = "SETTING_SCOPE";
    /// Every store of the tenant.
    Tenant = "TENANT",
    /// Every store of one brand.
    Brand = "BRAND",
    /// Every store in one store group.
    StoreGroup = "STORE_GROUP",
    /// One store.
    Store = "STORE",
    /// Every store of the tenant whose published `locale` names one country; its scope id is the
    /// ISO 3166-1 alpha-2 code, in capitals
    /// ([ADR-0318](../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)).
    Country = "COUNTRY",
}

wire_enum! {
    /// The shape of a setting's value, from which the console draws its form.
    SettingKind, prefix = "SETTING_KIND";
    /// One value from a fixed list, each value a wire token.
    Choice = "CHOICE",
    /// A whole number between two bounds, counting a [`SettingUnit`].
    Int = "INT",
    /// On or off: `true` or `false`.
    Bool = "BOOL",
    /// One identifier, a ULID string, or `null` for none.
    Ulid = "ULID",
    /// One display category of the tenant's layout, by its ULID string, or `null` for none
    /// ([ADR-0312](../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
    /// decision 3). The console offers the tenant's display categories.
    DisplayCategory = "DISPLAY_CATEGORY",
    /// A list of distinct identifiers, each a ULID string, up to a maximum.
    UlidList = "ULID_LIST",
    /// The `receipt` node's templates: a base template and at most one per sales channel, as
    /// [`crate::receipt::ReceiptTemplates`] holds them (ADR-0207).
    ReceiptTemplates = "RECEIPT_TEMPLATES",
    /// The `order_channels` node's order types, as
    /// [`crate::order_channels::check_order_types`] takes them (ADR-0260).
    OrderTypes = "ORDER_TYPES",
    /// The `order_channels` node's sale sources, as [`crate::order_channels::check_sources`] takes
    /// them (ADR-0260).
    SaleSources = "SALE_SOURCES",
    /// The `wording` node's texts by language and message key, as
    /// [`crate::wording::check_texts`] takes them (ADR-0273). Merged per language and key across
    /// scopes rather than taken whole.
    Wording = "WORDING",
    /// A list of distinct language tags, up to a maximum (ADR-0273).
    LanguageList = "LANGUAGE_LIST",
    /// The `receipt` node's print bindings, as [`crate::receipt::check_print_bindings`] takes them
    /// (ADR-0297).
    PrintBindings = "PRINT_BINDINGS",
    /// The `receipt` node's named templates, as [`crate::receipt::check_document_templates`] takes
    /// them (ADR-0297).
    DocumentTemplates = "DOCUMENT_TEMPLATES",
}

wire_enum! {
    /// What a whole-number setting counts, so the console can name it in the operator's language.
    ///
    /// A label, not a conversion: what the number means is fixed by the field and by the edge's
    /// reader of it, and the unit only says how to name it.
    SettingUnit, prefix = "SETTING_UNIT";
    /// Seconds.
    Seconds = "SECONDS",
    /// Minutes.
    Minutes = "MINUTES",
    /// A number of times or of things, which the setting's own name says — attempts, copies.
    Count = "COUNT",
    /// An amount of money in the store currency's minor unit: đồng for VND, cents for USD
    /// (`docs/naming-and-api.md` §3.2). A setting at the tenant may reach stores in more than one
    /// currency, so the number is the store's own currency's, whichever that is.
    MinorUnits = "MINOR_UNITS",
    /// A whole percentage: `10` is ten percent.
    Percent = "PERCENT",
    /// Hours.
    Hours = "HOURS",
    /// Milliseconds.
    Milliseconds = "MILLISECONDS",
    /// Grams.
    Grams = "GRAMS",
    /// Days.
    Days = "DAYS",
}

/// What a setting's value is, and what the register holds it to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingShape {
    /// One value from a fixed list, each value a wire token.
    Choice {
        /// Every value the setting takes.
        values: Vec<&'static str>,
        /// The value a store runs when nothing sets one.
        default: &'static str,
        /// The value a new store is given, when the owner chose one other than the default.
        preset: Option<&'static str>,
    },
    /// A whole number from `min` to `max`, both included.
    Int {
        /// The smallest value it takes.
        min: i64,
        /// The largest value it takes.
        max: i64,
        /// What the number counts.
        unit: SettingUnit,
        /// The value a store runs when nothing sets one.
        default: i64,
        /// The value a new store is given, when the owner chose one other than the default.
        preset: Option<i64>,
    },
    /// On or off.
    Bool {
        /// The value a store runs when nothing sets one.
        default: bool,
        /// The value a new store is given, when the owner chose one other than the default.
        preset: Option<bool>,
    },
    /// One identifier, such as a package version, or none: a ULID string or `null`. Whether it names
    /// something that exists is the cloud's check, not the register's. Its default is none, and a new
    /// store is given none.
    Ulid,
    /// Distinct identifiers, each a ULID string, at most `max` of them. Its default is the empty
    /// list, and a new store is given that.
    UlidList {
        /// The most the list holds.
        max: usize,
    },
    /// One display category, by its id, or none: a ULID string or `null`, as [`Self::Ulid`], which
    /// the console edits by picking one of the tenant's display categories (ADR-0312 decision 3).
    /// Its default is none, and a new store is given none.
    DisplayCategory,
    /// A set of receipt templates, as [`crate::receipt::check_templates`] takes them: an object,
    /// which is structure and never free text (ADR-0207 decision 3). Its default is the empty set,
    /// which prints every receipt as before, and a new store is given that.
    ReceiptTemplates,
    /// A list of order types, each a token, its base kind, its names, whether it is active, whether
    /// it is the default and the sources it applies to (ADR-0260). Its default is the three
    /// built-ins, and a new store is given that.
    OrderTypes,
    /// A list of sale sources, each a token, its names and whether it is active (ADR-0260). Its
    /// default is the empty list, the built-ins only, and a new store is given that.
    SaleSources,
    /// Texts by language and message key, as [`crate::wording::check_texts`] takes them
    /// (ADR-0273). Its default is none, the shipped catalogues, and a new store is given that. A
    /// store runs, for each language and key, the most specific scope's text.
    Wording,
    /// Distinct language tags, at most `max` of them. Its default is the empty list.
    LanguageList {
        /// The most the list holds.
        max: usize,
    },
    /// A list of print bindings, as [`crate::receipt::check_print_bindings`] takes them
    /// (ADR-0297 decision 3). Its default is the empty list, which prints every document as before,
    /// and a new store is given that.
    PrintBindings,
    /// A list of named print templates, as [`crate::receipt::check_document_templates`] takes them
    /// (ADR-0297 decision 2). Its default is the empty list, which prints every document as before.
    DocumentTemplates,
}

/// Why a value is not one a setting takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ValueRefusal {
    /// A choice's value is not one of its tokens.
    #[error("it is not one of the setting's values")]
    NotOneOfItsValues,
    /// A whole-number setting's value is not a whole number.
    #[error("it is not a whole number")]
    NotAWholeNumber,
    /// A whole-number setting's value is outside its bounds, or a list is longer than its maximum.
    #[error("it is outside the setting's bounds")]
    OutOfRange,
    /// An identifier setting's value is not a ULID string (or `null`), or a list's is not a list of
    /// distinct ULID strings.
    #[error("it is not an identifier")]
    NotAnIdentifier,
    /// An on-or-off setting's value is not `true` or `false`.
    #[error("it is not true or false")]
    NotTrueOrFalse,
    /// A receipt-templates setting's value is not a set of templates
    /// ([`crate::receipt::TemplateRefusal::NotATemplate`]). One over the templates' limits is
    /// [`Self::OutOfRange`].
    #[error("it is not a set of receipt templates")]
    NotATemplate,
    /// An order-types or sale-sources value is not a list of sound entries
    /// ([`crate::order_channels::ListRefusal::NotAList`]). One over its limits is
    /// [`Self::OutOfRange`].
    #[error("it is not a list of order types or sale sources")]
    NotAList,
    /// A wording value is not texts by language and key, or a language list is not distinct
    /// language tags ([`crate::wording::WordingRefusal::NotWording`]). One over its limits is
    /// [`Self::OutOfRange`].
    #[error("it is not wording a store can show")]
    NotWording,
    /// A print-bindings value is not a list of sound bindings
    /// ([`crate::receipt::BindingRefusal::NotABinding`]). One over its limits is
    /// [`Self::OutOfRange`].
    #[error("it is not a list of print bindings")]
    NotPrintBindings,
    /// A print binding pairs an event with a document the table does not, or sends a document where
    /// it may not print ([`crate::receipt::BindingRefusal::NotPrintable`]).
    #[error("it binds a document to an event or a printer it may not print at")]
    NotPrintable,
    /// A print binding prints none of a document another setting switches off
    /// ([`crate::receipt::BindingRefusal::SwitchedElsewhere`]).
    #[error("another setting switches that document off")]
    SwitchedElsewhere,
    /// A print binding names a template, or a named template is for, a document kind this release
    /// prints no named template on ([`crate::receipt::BindingRefusal::NamesATemplate`],
    /// [`crate::receipt::DocumentTemplateRefusal::KindNotTemplated`]).
    #[error("it templates a document this release prints no named template on")]
    NamesATemplate,
}

/// One setting: a field on a published node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// The published node the value travels in, such as `shift`.
    pub node: &'static str,
    /// The field on that node, such as `no_shift_selling`.
    pub field: &'static str,
    /// What the value is: the values it takes, the value a store runs when nothing sets one — which
    /// is what the edge did before the setting existed (ADR-0160 decision 1) — and the value a new
    /// store is given, which the owner chose.
    pub shape: SettingShape,
    /// Where the setting may be written.
    pub scopes: &'static [SettingScope],
    /// The first release that honours the setting. A store running an earlier release is not
    /// offered it (ADR-0160 decision 5).
    pub since: &'static str,
    /// The value, if any, that is written only with a recorded confirmation of a notice
    /// ([ADR-0169](../../../docs/adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)).
    pub confirm: Option<Confirm>,
    /// What the setting decides, in one sentence.
    pub summary: &'static str,
}

/// A value of a setting that the cloud writes only when the person writing it confirms a notice,
/// and records that they did
/// ([ADR-0169](../../../docs/adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)
/// decision 1).
///
/// For a value that records something about a person, which data protection law lets a tenant do
/// only on a lawful basis it has told its staff about, and for a number that deletes something for good
/// when it is lowered
/// ([ADR-0374](../../../docs/adr/0374-event-retention-is-a-setting-of-the-register.md) decision 3). The
/// register says which; the notice's wording is its translation's, so nothing here names a country.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// What needs confirming.
    pub when: ConfirmWhen,
    /// The translation key of the sentence the person confirms,
    /// `settings.item.<node>.<field>.confirm`.
    pub notice: &'static str,
}

/// Which change of a setting needs a recorded confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmWhen {
    /// Running this wire token. Never the setting's default or its preset, so a store runs it only
    /// after somebody confirmed it.
    Value(&'static str),
    /// Running a smaller whole number than before, whichever it is: a store that runs none runs the
    /// default.
    Lowered,
}

impl ConfirmWhen {
    /// The one value that needs confirming, or `None` where it is a change that does.
    #[must_use]
    pub const fn value(self) -> Option<&'static str> {
        match self {
            Self::Value(value) => Some(value),
            Self::Lowered => None,
        }
    }

    /// The word a snapshot or a refusal names it by. No setting has a value `lowered`: a value is a wire
    /// token, in capitals.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Value(value) => value,
            Self::Lowered => "lowered",
        }
    }
}

/// The settings whose write needs a console permission beyond `console.config.publish`, which the
/// settings routes already ask for, by key
/// ([ADR-0294](../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
/// decision 3). Each id is a permission of the console's catalogue, which the cloud holds this table
/// against.
pub const OWN_PERMISSIONS: &[(&str, &str)] = &[
    ("receipt.print_bindings", "console.print_bindings.manage"),
    // Masking somebody for good is the Data Protection contact's act (ADR-0076, ADR-0362).
    ("people.archived_kept_days", "console.subjects.manage"),
    (
        "receipt.document_templates",
        "console.print_templates.manage",
    ),
];

impl Setting {
    /// The console permission a write of this setting needs beyond `console.config.publish`, or
    /// `None` when that is all it needs ([`OWN_PERMISSIONS`]).
    #[must_use]
    pub fn own_permission(&self) -> Option<&'static str> {
        let key = self.key();
        OWN_PERMISSIONS
            .iter()
            .find(|(setting, _)| *setting == key)
            .map(|(_, permission)| *permission)
    }

    /// The setting's key, `node.field`, which names it in the register and in the console.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}.{}", self.node, self.field)
    }

    /// The shape's kind, from which the console draws its form.
    #[must_use]
    pub const fn kind(&self) -> SettingKind {
        match self.shape {
            SettingShape::Choice { .. } => SettingKind::Choice,
            SettingShape::Int { .. } => SettingKind::Int,
            SettingShape::Bool { .. } => SettingKind::Bool,
            SettingShape::Ulid => SettingKind::Ulid,
            SettingShape::DisplayCategory => SettingKind::DisplayCategory,
            SettingShape::UlidList { .. } => SettingKind::UlidList,
            SettingShape::ReceiptTemplates => SettingKind::ReceiptTemplates,
            SettingShape::OrderTypes => SettingKind::OrderTypes,
            SettingShape::SaleSources => SettingKind::SaleSources,
            SettingShape::Wording => SettingKind::Wording,
            SettingShape::LanguageList { .. } => SettingKind::LanguageList,
            SettingShape::PrintBindings => SettingKind::PrintBindings,
            SettingShape::DocumentTemplates => SettingKind::DocumentTemplates,
        }
    }

    /// The value a store runs when nothing sets one, as the node carries it.
    #[must_use]
    pub fn default_value(&self) -> serde_json::Value {
        match &self.shape {
            SettingShape::Choice { default, .. } => serde_json::Value::from(*default),
            SettingShape::Int { default, .. } => serde_json::Value::from(*default),
            SettingShape::Bool { default, .. } => serde_json::Value::from(*default),
            SettingShape::Ulid | SettingShape::DisplayCategory => serde_json::Value::Null,
            SettingShape::UlidList { .. }
            | SettingShape::SaleSources
            | SettingShape::LanguageList { .. }
            | SettingShape::PrintBindings
            | SettingShape::DocumentTemplates => serde_json::Value::Array(Vec::new()),
            SettingShape::ReceiptTemplates | SettingShape::Wording => {
                serde_json::Value::Object(serde_json::Map::new())
            }
            SettingShape::OrderTypes => {
                serde_json::to_value(crate::order_channels::built_in_types())
                    .unwrap_or_else(|_| serde_json::Value::Array(Vec::new()))
            }
        }
    }

    /// The value a new store is given, as the node carries it, or `None` to leave a new store on
    /// the default.
    #[must_use]
    pub fn preset_value(&self) -> Option<serde_json::Value> {
        match &self.shape {
            SettingShape::Choice { preset, .. } => preset.map(serde_json::Value::from),
            SettingShape::Int { preset, .. } => preset.map(serde_json::Value::from),
            SettingShape::Bool { preset, .. } => preset.map(serde_json::Value::from),
            SettingShape::Ulid
            | SettingShape::DisplayCategory
            | SettingShape::UlidList { .. }
            | SettingShape::ReceiptTemplates
            | SettingShape::OrderTypes
            | SettingShape::SaleSources
            | SettingShape::Wording
            | SettingShape::LanguageList { .. }
            | SettingShape::PrintBindings
            | SettingShape::DocumentTemplates => None,
        }
    }

    /// Whether `value` is one the setting takes.
    ///
    /// A choice takes one of its tokens, as a string. A whole number takes a JSON integer from its
    /// minimum to its maximum, both included — not `120.0`, not `"120"`. A switch takes `true` or
    /// `false`, not `"true"` or `1`. Exact on purpose: the node's reader at the edge reads the same
    /// JSON type, and a value it would read as something else is refused here rather than there.
    ///
    /// # Errors
    ///
    /// [`ValueRefusal`] naming what is wrong with the value.
    pub fn check(&self, value: &serde_json::Value) -> Result<(), ValueRefusal> {
        match &self.shape {
            SettingShape::Choice { values, .. } => value
                .as_str()
                .is_some_and(|token| values.contains(&token))
                .then_some(())
                .ok_or(ValueRefusal::NotOneOfItsValues),
            SettingShape::Int { min, max, .. } => {
                let number = value.as_i64().ok_or(ValueRefusal::NotAWholeNumber)?;
                (*min..=*max)
                    .contains(&number)
                    .then_some(())
                    .ok_or(ValueRefusal::OutOfRange)
            }
            SettingShape::Bool { .. } => value
                .is_boolean()
                .then_some(())
                .ok_or(ValueRefusal::NotTrueOrFalse),
            SettingShape::Ulid | SettingShape::DisplayCategory => (value.is_null()
                || is_ulid(value))
            .then_some(())
            .ok_or(ValueRefusal::NotAnIdentifier),
            SettingShape::UlidList { max } => {
                let items = value.as_array().ok_or(ValueRefusal::NotAnIdentifier)?;
                let distinct = items.iter().enumerate().all(|(index, item)| {
                    is_ulid(item) && !items.iter().take(index).any(|earlier| earlier == item)
                });
                if !distinct {
                    return Err(ValueRefusal::NotAnIdentifier);
                }
                (items.len() <= *max)
                    .then_some(())
                    .ok_or(ValueRefusal::OutOfRange)
            }
            SettingShape::ReceiptTemplates => crate::receipt::check_templates(value)
                .map(|_| ())
                .map_err(|refusal| match refusal {
                    crate::receipt::TemplateRefusal::NotATemplate => ValueRefusal::NotATemplate,
                    crate::receipt::TemplateRefusal::OverLimit => ValueRefusal::OutOfRange,
                }),
            SettingShape::OrderTypes => {
                crate::order_channels::check_order_types(value).map_err(list_refusal)
            }
            SettingShape::SaleSources => {
                crate::order_channels::check_sources(value).map_err(list_refusal)
            }
            SettingShape::Wording => crate::wording::check_texts(value)
                .map(|_| ())
                .map_err(wording_refusal),
            SettingShape::LanguageList { max } => {
                crate::wording::check_languages(value, *max).map_err(wording_refusal)
            }
            SettingShape::PrintBindings => crate::receipt::check_print_bindings(value)
                .map(|_| ())
                .map_err(binding_refusal),
            SettingShape::DocumentTemplates => crate::receipt::check_document_templates(value)
                .map(|_| ())
                .map_err(document_template_refusal),
        }
    }

    /// Whether writing `value` needs a recorded confirmation: whether it is the value the setting's
    /// [`Confirm`] names. Any other value, and a setting with no `confirm`, needs none.
    #[must_use]
    pub fn needs_confirming(&self, value: &serde_json::Value) -> bool {
        self.confirm
            .and_then(|confirm| confirm.when.value())
            .is_some_and(|confirmed| value.as_str() == Some(confirmed))
    }

    /// Whether a store that ran `before` and would run `after`, each `None` for a store with no value of
    /// its own, needs a recorded confirmation for the change: it starts running the value the setting's
    /// [`Confirm`] names, or a number the setting confirms the lowering of goes down.
    #[must_use]
    pub fn change_needs_confirming(
        &self,
        before: Option<&serde_json::Value>,
        after: Option<&serde_json::Value>,
    ) -> bool {
        match self.confirm.map(|confirm| confirm.when) {
            None => false,
            Some(ConfirmWhen::Value(_)) => {
                before != after && after.is_some_and(|value| self.needs_confirming(value))
            }
            Some(ConfirmWhen::Lowered) => {
                let default = self.default_value();
                // A value that is no whole number is one no store reads, so it runs the default.
                let runs = |value: Option<&serde_json::Value>| {
                    value
                        .and_then(serde_json::Value::as_i64)
                        .or_else(|| default.as_i64())
                };
                runs(after) < runs(before)
            }
        }
    }

    /// What the setting takes, for the sentence a refusal says: its tokens, its bounds, or `true or
    /// false`.
    #[must_use]
    pub fn takes(&self) -> String {
        match &self.shape {
            SettingShape::Choice { values, .. } => values.join(", "),
            SettingShape::Int { min, max, .. } => format!("a whole number from {min} to {max}"),
            SettingShape::Bool { .. } => "true or false".to_owned(),
            SettingShape::Ulid => "an identifier or null".to_owned(),
            SettingShape::DisplayCategory => "a display category's identifier or null".to_owned(),
            SettingShape::UlidList { max } => format!("at most {max} distinct identifiers"),
            SettingShape::ReceiptTemplates => RECEIPT_TEMPLATES_TAKE.to_owned(),
            SettingShape::OrderTypes => ORDER_TYPES_TAKE.to_owned(),
            SettingShape::SaleSources => SALE_SOURCES_TAKE.to_owned(),
            SettingShape::Wording => WORDING_TAKE.to_owned(),
            SettingShape::LanguageList { max } => {
                format!("at most {max} distinct language tags, each 2 or 3 lowercase letters")
            }
            SettingShape::PrintBindings => PRINT_BINDINGS_TAKE.to_owned(),
            SettingShape::DocumentTemplates => DOCUMENT_TEMPLATES_TAKE.to_owned(),
        }
    }
}

/// A wording refusal as a setting's.
const fn binding_refusal(refusal: crate::receipt::BindingRefusal) -> ValueRefusal {
    match refusal {
        crate::receipt::BindingRefusal::NotABinding => ValueRefusal::NotPrintBindings,
        crate::receipt::BindingRefusal::NotPrintable => ValueRefusal::NotPrintable,
        crate::receipt::BindingRefusal::SwitchedElsewhere => ValueRefusal::SwitchedElsewhere,
        crate::receipt::BindingRefusal::NamesATemplate => ValueRefusal::NamesATemplate,
        crate::receipt::BindingRefusal::OverLimit => ValueRefusal::OutOfRange,
    }
}

/// A named-template refusal as a setting's.
const fn document_template_refusal(
    refusal: crate::receipt::DocumentTemplateRefusal,
) -> ValueRefusal {
    match refusal {
        crate::receipt::DocumentTemplateRefusal::NotATemplate => ValueRefusal::NotATemplate,
        crate::receipt::DocumentTemplateRefusal::KindNotTemplated => ValueRefusal::NamesATemplate,
        crate::receipt::DocumentTemplateRefusal::OverLimit => ValueRefusal::OutOfRange,
    }
}

const DOCUMENT_TEMPLATES_TAKE: &str = "at most 64 named print templates, each a `template_id`, a \
     `PRINT_DOCUMENT_KIND_*` this release prints a template on (`_KITCHEN_TICKET`) and at most 4 \
     header and 4 footer translation keys, in at most 16 KiB";

const PRINT_BINDINGS_TAKE: &str = "at most 64 print bindings, each a `binding_id`, the event \
     whose commit prints it, a `PRINT_DOCUMENT_KIND_*` the event may print, a `PRINT_TARGET_*` that \
     kind may print at (a station's id for `_STATION`, a printer's for `_PRINTER`), 0 to 5 copies \
     and at most 16 sales channels, in at most 16 KiB";

const fn wording_refusal(refusal: crate::wording::WordingRefusal) -> ValueRefusal {
    match refusal {
        crate::wording::WordingRefusal::NotWording => ValueRefusal::NotWording,
        crate::wording::WordingRefusal::OverLimit => ValueRefusal::OutOfRange,
    }
}

/// What a wording setting takes, for a refusal and for the register.
const WORDING_TAKE: &str = "texts by language (at most 8, each 2 or 3 lowercase letters) and \
     message key, at most 400 in all, each 1 to 300 characters with no `<`, `>` or control \
     character, a sound ICU message using exactly its English message's arguments, for a key the \
     front end's catalogue has";

/// A list's refusal as a setting's.
const fn list_refusal(refusal: crate::order_channels::ListRefusal) -> ValueRefusal {
    match refusal {
        crate::order_channels::ListRefusal::NotAList => ValueRefusal::NotAList,
        crate::order_channels::ListRefusal::OverLimit => ValueRefusal::OutOfRange,
    }
}

/// What an order-types setting takes, for a refusal and for the register.
const ORDER_TYPES_TAKE: &str = "at most 32 order types, each an `ORDER_TYPE_*` token of at most 48 \
     characters, its base kind (`ORDER_TYPE_DINE_IN`, `_TAKEAWAY` or `_DELIVERY`; a built-in's is \
     itself), names in at most 4 languages (`en` required for a new token), whether it is active, \
     whether it is the one default, and at most 3 of `SALE_SOURCE_QR`, `_API` and `_APP` it \
     applies to";

/// What a sale-sources setting takes, for a refusal and for the register.
const SALE_SOURCES_TAKE: &str = "at most 64 sale sources, each a `SALE_SOURCE_*` token of at most \
     48 characters other than `SALE_SOURCE_APP`, names in at most 4 languages (`en` required for a \
     new token) and whether it is active";

/// What a receipt-templates setting takes, for a refusal and for the register.
const RECEIPT_TEMPLATES_TAKE: &str = "a base receipt template and at most one per sales channel, \
     each with at most 4 header and 4 footer translation keys, its optional sections, at most 64 \
     custom fields and its person's copies, in at most 16 KiB";

/// Whether `value` is a string holding a ULID.
fn is_ulid(value: &serde_json::Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.parse::<crate::ulid::Ulid>().is_ok())
}

/// The scopes of a setting that applies to a whole store: every scope ADR-0160 decision 3 names, and
/// the country (ADR-0318 decision 5).
const STORE_WIDE: &[SettingScope] = &[
    SettingScope::Tenant,
    SettingScope::Brand,
    SettingScope::Country,
    SettingScope::StoreGroup,
    SettingScope::Store,
];

/// The scope of a setting about a tenant's people rather than about a store: the tenant alone. A
/// person may work at every store of the tenant, so a value for one store could not be applied to
/// what is theirs.
const TENANT_ONLY: &[SettingScope] = &[SettingScope::Tenant];

/// The scope of a setting a store's own people decide: that store alone.
const STORE_ONLY: &[SettingScope] = &[SettingScope::Store];

/// The first release after 0.14.0. Tags are cut from `main`, so the next release carries everything
/// merged before it, whatever number it is given.
pub(crate) const NEXT_RELEASE: &str = "0.14.1";

/// The `since` of a setting the cloud applies itself rather than a store's edge: every release
/// honours it, because the release a store runs does not decide it (ADR-0160 decision 5).
const EVERY_RELEASE: &str = "0.0.0";

/// Every setting, in the order the register lists them: each node's settings in turn, in the
/// order `docs/configuration.md` prints them.
#[must_use]
pub fn register() -> Vec<Setting> {
    [
        nodes::shift_settings(),
        nodes::drawer_settings(),
        nodes::session_settings(),
        nodes::permission_settings(),
        nodes::printing_settings(),
        nodes::receipt_template_settings(),
        legal_nodes::receipt_modifier_rows_settings(),
        print_nodes::print_binding_settings(),
        print_nodes::document_template_settings(),
        nodes::qr_settings(),
        kitchen_nodes::kitchen_release_settings(),
        guest_nodes::ordering_hours_settings(),
        kitchen_nodes::kitchen_settings(),
        guest_nodes::guest_menu_settings(),
        guest_nodes::guest_status_settings(),
        guest_nodes::silent_store_settings(),
        locale_nodes::locale_settings(),
        nodes::tender_key_settings(),
        nodes::counter_settings(),
        order_channel_settings(),
        nodes::scan_settings(),
        nodes::weighing_settings(),
        nodes::kiosk_settings(),
        menu_screen_nodes::menu_screen_settings(),
        nodes::tabs_settings(),
        nodes::backup_settings(),
        config_history_nodes::config_history_settings(),
        retention_nodes::retention_settings(),
        people_nodes::people_settings(),
        nodes::billing_settings(),
        discount_nodes::discount_settings(),
        einvoice_nodes::einvoice_settings(),
        legal_nodes::einvoice_combo_rows_settings(),
        einvoice_nodes::card_confirm_settings(),
        correction_nodes::correction_settings(),
        nodes::package_settings(),
        wording_nodes::wording_settings(),
        store_lan_nodes::store_lan_settings(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Every value of a wire enum but its `*_UNSPECIFIED`, which is never a choice.
fn choices<E: WireEnum>() -> Vec<&'static str> {
    E::ALL
        .iter()
        .filter(|value| **value != E::UNSPECIFIED)
        .map(|value| value.as_wire())
        .collect()
}

/// A scalar value as one fact of the snapshot or one cell of the register: a token bare, a number
/// or a boolean as JSON writes it.
fn scalar(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// Renders the register in the committed snapshot format, one fact per line.
///
/// Sorted, so the output depends on what the register holds and not on its order. A bare key, a
/// `kind=`, a `value=` and a `scope=` line are contracts: a value stored in the cloud and an edge on
/// an older release both rely on them. A `default=`, a `preset=`, a `since=`, a whole number's
/// `min=`, `max=` and `unit=` lines, and an identifier list's `max=` line may change. A `confirm=` line is a contract too: dropping a
/// confirmation takes an ADR (ADR-0169).
#[must_use]
pub fn render_snapshot() -> String {
    render_snapshot_of(&register())
}

/// [`render_snapshot`] for any list of settings, so a test can render a shape the register does not
/// use yet.
fn render_snapshot_of(settings: &[Setting]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for setting in settings {
        let key = setting.key();
        lines.push(key.clone());
        lines.push(format!("{key}\tkind={}", setting.kind()));
        match &setting.shape {
            SettingShape::Choice { values, .. } => {
                for value in values {
                    lines.push(format!("{key}\tvalue={value}"));
                }
            }
            SettingShape::Int { min, max, unit, .. } => {
                lines.push(format!("{key}\tmin={min}"));
                lines.push(format!("{key}\tmax={max}"));
                lines.push(format!("{key}\tunit={unit}"));
            }
            SettingShape::Bool { .. } => {
                lines.push(format!("{key}\tvalue=false"));
                lines.push(format!("{key}\tvalue=true"));
            }
            SettingShape::Ulid | SettingShape::DisplayCategory | SettingShape::ReceiptTemplates => {
            }
            SettingShape::UlidList { max } | SettingShape::LanguageList { max } => {
                lines.push(format!("{key}\tmax={max}"));
            }
            SettingShape::OrderTypes => lines.push(format!(
                "{key}\tmax={}",
                crate::order_channels::MAX_ORDER_TYPES
            )),
            SettingShape::SaleSources => {
                lines.push(format!("{key}\tmax={}", crate::order_channels::MAX_SOURCES));
            }
            SettingShape::Wording => {
                lines.push(format!("{key}\tmax={}", crate::wording::MAX_TEXTS));
            }
            SettingShape::PrintBindings => {
                lines.push(format!("{key}\tmax={}", crate::receipt::BINDINGS_MAX));
            }
            SettingShape::DocumentTemplates => {
                lines.push(format!(
                    "{key}\tmax={}",
                    crate::receipt::DOCUMENT_TEMPLATES_MAX
                ));
            }
        }
        lines.push(format!(
            "{key}\tdefault={}",
            scalar(&setting.default_value())
        ));
        if let Some(preset) = setting.preset_value() {
            lines.push(format!("{key}\tpreset={}", scalar(&preset)));
        }
        for scope in setting.scopes {
            lines.push(format!("{key}\tscope={scope}"));
        }
        if let Some(confirm) = setting.confirm {
            lines.push(format!("{key}\tconfirm={}", confirm.when.as_str()));
        }
        if let Some(permission) = setting.own_permission() {
            lines.push(format!("{key}\tpermission={permission}"));
        }
        lines.push(format!("{key}\tsince={}", setting.since));
    }
    lines.sort();

    let mut out = String::from(
        "# Settings register snapshot. Generated from crates/pos-proto/src/settings.rs — do not\n\
         # hand-edit. Regenerate with:  just snapshot\n\
         #\n\
         # A REMOVED key, kind, value or scope line fails CI: a stored value and an older edge both\n\
         # rely on it, so it may be added to but never renamed or removed. A default, a preset, a\n\
         # since, a whole number's min, max and unit lines, and an identifier list's max line may\n\
         # change. ADR-0160 decision 9.\n\
         # A REMOVED confirm line fails CI too: it is a value written only with a recorded\n\
         # confirmation, and dropping that takes an ADR. ADR-0169.\n\
         # A permission line names the console permission a write needs beyond\n\
         # console.config.publish. ADR-0294 decision 3, ADR-0297.\n",
    );
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Renders `docs/configuration.md`, the register as an operator reads it.
#[must_use]
pub fn render_markdown() -> String {
    render_markdown_of(&register())
}

/// [`render_markdown`] for any list of settings, so a test can render a shape the register does not
/// use yet.
fn render_markdown_of(settings: &[Setting]) -> String {
    let mut out = String::from("# Configuration register\n\n");
    out.push_str(
        "Generated from `crates/pos-proto/src/settings.rs`. Do not edit by hand — run \
         `just snapshot`.\n\n\
         Every value a store may run differently is a setting: a typed field on a node of the \
         store's published configuration \
         ([ADR-0160](adr/0160-everything-a-store-runs-differently-is-published-configuration.md)). \
         A store whose configuration does not set a value runs the default, which is what the \
         edge did before the setting existed, so an upgrade changes nothing until someone sets \
         one. A value the edge does not recognise also reads as the default.\n\n\
         - **Values** is what a setting takes: one of a list of tokens, a whole number between \
         two bounds (both included), `true` and `false`, or identifiers of what the console \
         authors, such as package versions. The cloud refuses any other value \
         when it is written, and does not send a store one it would refuse.\n\
         - **Where it is set** lists the scopes a value may be written at, in the console's \
         settings or with `PUT /admin/settings`. A store runs the value of the most specific \
         scope that sets one: the store, then its store groups (the value written last, if two \
         disagree), then its country (the one its published locale names), then its brand, then \
         the tenant (ADR-0160 decision 3, \
         [ADR-0318](adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)).\n\
         - **New store** is the value the console gives a store it creates, where that differs \
         from the default.\n\
         - **Honoured from** is the first release that honours the setting. A store running an \
         earlier release ignores it.\n",
    );
    // Said only once a setting has such a value, so the page describes the register it prints.
    if settings.iter().any(|setting| setting.confirm.is_some()) {
        out.push_str(
            "- A value marked **confirmed**, or a lowering that is, is written only when the person writing it confirms \
             a notice, and the audit trail records who confirmed it and when \
             ([ADR-0169](adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)).\n",
        );
    }
    out.push('\n');
    out.push_str(
        "| Setting | Values | Default | New store | Where it is set | Honoured from | What it decides |\n",
    );
    out.push_str("|---|---|---|---|---|---|---|\n");
    for setting in settings {
        let values = match &setting.shape {
            SettingShape::Choice { values, .. } => values
                .iter()
                .map(|value| format!("`{value}`"))
                .collect::<Vec<_>>()
                .join(", "),
            SettingShape::Int { min, max, unit, .. } => {
                format!("{}, `{min}` to `{max}`", unit_phrase(*unit))
            }
            SettingShape::Bool { .. } => "`true`, `false`".to_owned(),
            SettingShape::Ulid => "an identifier, or `null` for none".to_owned(),
            SettingShape::DisplayCategory => {
                "a display category's identifier, or `null` for none".to_owned()
            }
            SettingShape::UlidList { max } => format!("up to {max} distinct identifiers"),
            SettingShape::ReceiptTemplates => RECEIPT_TEMPLATES_TAKE.to_owned(),
            SettingShape::OrderTypes => ORDER_TYPES_TAKE.to_owned(),
            SettingShape::SaleSources => SALE_SOURCES_TAKE.to_owned(),
            SettingShape::Wording => WORDING_TAKE.to_owned(),
            SettingShape::LanguageList { max } => format!("up to {max} distinct language tags"),
            SettingShape::PrintBindings => PRINT_BINDINGS_TAKE.to_owned(),
            SettingShape::DocumentTemplates => DOCUMENT_TEMPLATES_TAKE.to_owned(),
        };
        let values = match setting.confirm {
            Some(confirm) => match confirm.when {
                ConfirmWhen::Value(value) => format!("{values}; `{value}` is confirmed"),
                ConfirmWhen::Lowered => format!("{values}; lowering it is confirmed"),
            },
            None => values,
        };
        let scopes = setting
            .scopes
            .iter()
            .map(|scope| scope_label(*scope))
            .collect::<Vec<_>>()
            .join(", ");
        let cells = [
            format!("`{}`", setting.key()),
            values,
            format!("`{}`", scalar(&setting.default_value())),
            setting.preset_value().map_or_else(
                || "the default".to_owned(),
                |preset| format!("`{}`", scalar(&preset)),
            ),
            scopes,
            setting.since.to_owned(),
            setting.summary.to_owned(),
        ];
        for cell in cells {
            out.push_str("| ");
            out.push_str(&cell);
            out.push(' ');
        }
        out.push_str("|\n");
    }
    out
}

/// A whole number's unit, as the register's reader calls the number.
fn unit_phrase(unit: SettingUnit) -> &'static str {
    match unit {
        SettingUnit::Unspecified => "a whole number",
        SettingUnit::Seconds => "a whole number of seconds",
        SettingUnit::Minutes => "a whole number of minutes",
        SettingUnit::Count => "a count",
        SettingUnit::MinorUnits => "an amount in the store currency's minor unit",
        SettingUnit::Percent => "a whole percentage",
        SettingUnit::Hours => "a whole number of hours",
        SettingUnit::Milliseconds => "a whole number of milliseconds",
        SettingUnit::Grams => "a whole number of grams",
        SettingUnit::Days => "a whole number of days",
    }
}

/// A scope as the register's reader calls it.
fn scope_label(scope: SettingScope) -> &'static str {
    match scope {
        SettingScope::Unspecified => "unspecified",
        SettingScope::Tenant => "tenant",
        SettingScope::Brand => "brand",
        SettingScope::StoreGroup => "store group",
        SettingScope::Store => "store",
        SettingScope::Country => "country",
    }
}

#[cfg(test)]
mod tests;
