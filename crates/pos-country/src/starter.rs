// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a new store in a country may start its authoring from: tax classes, reason codes and
//! kitchen stations
//! ([ADR-0375](../../../docs/adr/0375-a-new-stores-starter-content-comes-from-its-country-pack.md)).
//!
//! Values only, like the rest of a pack. The new-store wizard offers them, adds what the chain
//! does not have yet, and HQ reviews that before anything reaches a store. A test over every
//! compiled-in pack in `pos-cloud` holds each class to a rate its pack states and each reason code
//! to an act that exists.

use pos_proto::locale::TaxRate;
use pos_proto::reason_codes::ReasonAction;

/// A name in every language its pack writes it in. English is required; it is what a reader whose
/// language the pack lacks is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarterName {
    /// The name in English.
    pub en: &'static str,
    /// The other languages, each a language tag such as `vi` and the name in it.
    pub translations: &'static [(&'static str, &'static str)],
}

/// One tax class and the standing rate it takes on every sales channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarterTaxClass {
    /// What the class is called, generic to a restaurant.
    pub name: StarterName,
    /// Its rate: the constant the pack's own rate table is built from, never a second figure. A
    /// rate the law grants for a time is not stated here ([`StarterContent::has_dated_rate`]).
    pub rate: TaxRate,
}

/// One reason code and the acts it may be given for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarterReasonCode {
    /// The code, such as `WRONG_ORDER`.
    pub code: &'static str,
    /// What staff read when they choose it.
    pub name: StarterName,
    /// The acts that offer it.
    pub applies_to: &'static [ReasonAction],
}

/// A country's starter content. Empty by default: a pack that states none is offered none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StarterContent {
    /// The tax classes, at their standing rates.
    pub tax_classes: Vec<StarterTaxClass>,
    /// The reason codes.
    pub reason_codes: Vec<StarterReasonCode>,
    /// The kitchen stations, the first being the default one.
    pub stations: Vec<StarterName>,
    /// Whether the country's law also grants a rate for a time. The starter leaves that rate out,
    /// because it would keep offering it after the law ends it; the wizard tells HQ to add it.
    pub has_dated_rate: bool,
}
