// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A named price list under a channel
//! ([ADR-0300](../../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)):
//! one delivery app may sell at its own prices, derived from the same base as the channel's.

use serde::{Deserialize, Serialize};

use super::MenuCatalog;
use crate::enums::SalesChannel;
use crate::wire_enum::Open;

/// The longest a price list's code may be, in characters.
pub const MAX_PRICE_LIST_CODE_LEN: usize = 32;

/// The most price lists one book carries (ADR-0300 decision 3).
pub const MAX_PRICE_LISTS: usize = 16;

/// A price list's code, the tenant's choice, such as `"APP_A"` (ADR-0300 decision 1).
///
/// 1–[`MAX_PRICE_LIST_CODE_LEN`] of `A–Z`, `0–9` and `_`, starting with a letter. It names a list
/// of prices, never a vendor: the store compares codes and decides nothing else with one. Read from
/// the wire as any string, so one malformed code never refuses a whole node; it simply matches no
/// well-formed one. The cloud checks it with [`is_valid`](Self::is_valid) before it publishes one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(transparent)]
pub struct PriceListCode(Box<str>);

impl PriceListCode {
    /// The code `value` spells, when it is well formed.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let code = Self(value.into());
        code.is_valid().then_some(code)
    }

    /// Whether the code is well formed.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let mut chars = self.0.chars();
        self.0.len() <= MAX_PRICE_LIST_CODE_LEN
            && chars.next().is_some_and(|first| first.is_ascii_uppercase())
            && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    }

    /// The code as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An optional price list code on an event, read leniently
/// ([ADR-0302](../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
/// decision 4): a value that is not a well-formed code, or not a string, reads as absent, so the
/// line reads as the channel's rather than the event failing to decode, and a recorded code is
/// always one [`PriceListCode::is_valid`] admits.
pub(crate) fn lenient_price_list_code<'de, D>(
    deserializer: D,
) -> Result<Option<PriceListCode>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(serde_json::Value::deserialize(deserializer)?
        .as_str()
        .and_then(PriceListCode::parse))
}

impl core::fmt::Display for PriceListCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One price list's catalog within a [`super::MenuBook`]: the channel's catalog with the list's
/// prices (ADR-0300 decision 3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PriceListCatalog {
    /// The channel the list sits under. `Open`, as [`super::ChannelCatalog`]'s is.
    pub sales_channel: Open<SalesChannel>,
    /// The list.
    pub price_list_code: PriceListCode,
    /// The catalog an order priced from the list is priced from.
    pub catalog: MenuCatalog,
}

#[cfg(test)]
mod tests {
    use super::PriceListCode;

    #[test]
    fn a_code_is_upper_case_letters_digits_and_underscores_starting_with_a_letter() {
        assert!(PriceListCode::parse("APP_A").is_some());
        assert!(PriceListCode::parse("A1").is_some());
        for refused in [
            "",
            "app_a",
            "1APP",
            "_APP",
            "APP-A",
            "APP A",
            &"A".repeat(33),
        ] {
            assert!(PriceListCode::parse(refused).is_none(), "{refused:?}");
        }
        assert!(PriceListCode::parse(&"A".repeat(32)).is_some());
    }
}
