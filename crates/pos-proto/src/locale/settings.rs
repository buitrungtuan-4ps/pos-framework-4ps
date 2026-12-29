// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The settings a store keeps on its `locale` node, beside the country's own fields.

use serde::{Deserialize, Serialize};

use super::{ComboComponentVoid, ComboTaxMode, TaxRounding};
use crate::wire_enum;
use crate::wire_enum::{Open, is_absent};

wire_enum! {
    /// The moment a bill is taxed at
    /// ([ADR-0355](../../../../docs/adr/0355-a-bill-keeps-the-terms-it-opened-with.md) decision 5): whether
    /// a rate published after a bill opened may reach it.
    TaxPoint, prefix = "TAX_POINT";
    /// The bill's opening: its rates stand until it settles.
    BillOpened = "BILL_OPENED",
    /// Its payment: a bill whose rates have changed is not paid until somebody takes the new ones.
    Settled = "SETTLED",
}

impl TaxPoint {
    /// The moment a store applies: `TAX_POINT_UNSPECIFIED` reads as the default, [`Self::Settled`].
    #[must_use]
    pub const fn effective(self) -> Self {
        match self {
            Self::Unspecified | Self::Settled => Self::Settled,
            Self::BillOpened => Self::BillOpened,
        }
    }
}

/// The settings on the published `locale` node, as far as the register reads it (ADR-0160).
///
/// The node is older than this type: the cloud's locale publish writes the store's currency,
/// timezone, cutoff, tax posture and cash rounding onto it from the store's country pack, and the
/// edge reads those through [`PublishedLocale`], the node's other view. This type carries only the
/// fields that are settings in [`crate::settings`], which the cloud writes beside them, and leaves
/// the rest to that view. It has no `deny_unknown_fields`, so a node carrying the country's fields
/// parses, and so does one carrying a field from a newer release.
///
/// Every default is what the edge did before the field existed, so a node without a field runs a
/// store as it ran before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct LocaleSettings {
    /// How the store rounds each tax amount and each fee. Read it through
    /// [`LocaleSettings::tax_rounding`], which gives an absent or unknown value its default. Left
    /// off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub tax_rounding: Open<TaxRounding>,
    /// What a combo line's tax is computed on (ADR-0295 decision 1). Read it through
    /// [`LocaleSettings::combo_tax_mode`]. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub combo_tax_mode: Open<ComboTaxMode>,
    /// What voiding one component of a combo does (ADR-0295 decision 9). Read it through
    /// [`LocaleSettings::combo_component_void`]. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub combo_component_void: Open<ComboComponentVoid>,
    /// Whether a bill's rates may be taken again before it is paid (ADR-0355 decision 5). Read it through
    /// [`LocaleSettings::tax_point`]. Left off the wire while absent.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub tax_point: Open<TaxPoint>,
}

impl LocaleSettings {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "locale";

    /// How the store rounds each tax amount and each fee.
    ///
    /// An absent value, `TAX_ROUNDING_UNSPECIFIED`, and a value this release does not know all read
    /// as [`TaxRounding::HalfUp`], the default and what every store did before the setting existed.
    /// A value from a newer release is never offered to a store that cannot honour it (ADR-0160
    /// decision 5), so the default is what such a store was running anyway.
    #[must_use]
    pub fn tax_rounding(&self) -> TaxRounding {
        match self.tax_rounding.known() {
            TaxRounding::Unspecified | TaxRounding::HalfUp => TaxRounding::HalfUp,
            TaxRounding::Down => TaxRounding::Down,
        }
    }

    /// The store's combo tax mode, before a combo's own override: an absent, unspecified or
    /// unknown value reads as [`ComboTaxMode::AllocateByStandalonePrice`], the default.
    #[must_use]
    pub fn combo_tax_mode(&self) -> ComboTaxMode {
        self.combo_tax_mode.known().effective()
    }

    /// The store's rule for voiding one component, before a combo's own override: an absent,
    /// unspecified or unknown value reads as [`ComboComponentVoid::Refuse`], the default.
    #[must_use]
    pub fn combo_component_void(&self) -> ComboComponentVoid {
        self.combo_component_void.known().effective()
    }

    /// The moment a bill is taxed at: an absent, unspecified or unknown value reads as
    /// [`TaxPoint::Settled`], the default.
    #[must_use]
    pub fn tax_point(&self) -> TaxPoint {
        self.tax_point.known().effective()
    }
}
