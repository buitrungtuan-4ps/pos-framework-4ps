// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A role's discount ceiling per currency
//! ([ADR-0303](../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)).
//!
//! A role is the tenant's and a store is in one currency, so a role names a ceiling per currency.
//! The older single figure, [`RoleTemplate::discount_ceiling_minor`](crate::people::RoleTemplate),
//! is the ceiling in any currency the list does not name. Pure: nothing here reads a store, a clock
//! or a database.

use std::collections::BTreeSet;

use pos_proto::money::{CurrencyCode, Money};

/// The most currencies one role names a ceiling in. A list, not an unbounded map: a tenant in every
/// country this build carries fits well inside it.
pub const MAX_DISCOUNT_CEILINGS: usize = 32;

/// One ceiling as a request carries it: a currency and an amount in its minor unit. Read as text, so
/// that a bad code is refused naming `discount_ceilings` ([`read_discount_ceilings`]).
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
pub struct DiscountCeilingEntry {
    /// The ISO 4217 currency the ceiling is in.
    pub currency_code: String,
    /// The ceiling, a non-negative integer in that currency's minor unit.
    pub amount_minor: i64,
}

/// Why a list of ceilings was refused, each the `reason` the `400` names beside `discount_ceilings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CeilingsRefusal {
    /// More than [`MAX_DISCOUNT_CEILINGS`] entries.
    TooMany,
    /// A code that is not three upper-case letters.
    BadCurrency,
    /// An amount below zero.
    Negative,
    /// The same currency twice.
    Repeated,
}

impl CeilingsRefusal {
    /// The `reason` token of the refusal's detail.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::TooMany => "TOO_MANY",
            Self::BadCurrency => "INVALID_VALUE",
            Self::Negative => "OUT_OF_RANGE",
            Self::Repeated => "DUPLICATE",
        }
    }

    /// The refusal's message, naming the field and never a value beyond the rule.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::TooMany => "discount_ceilings names at most 32 currencies",
            Self::BadCurrency => "discount_ceilings needs ISO 4217 currency codes",
            Self::Negative => "discount_ceilings cannot be negative",
            Self::Repeated => "discount_ceilings names each currency once",
        }
    }
}

/// Reads a request's ceilings into the list a role stores: each checked, sorted by currency code.
///
/// # Errors
///
/// The first [`CeilingsRefusal`] found, in the order: too many, then entry by entry a bad code, a
/// negative amount, a repeated currency.
pub fn read_discount_ceilings(
    entries: &[DiscountCeilingEntry],
) -> Result<Vec<Money>, CeilingsRefusal> {
    if entries.len() > MAX_DISCOUNT_CEILINGS {
        return Err(CeilingsRefusal::TooMany);
    }
    let mut seen = BTreeSet::new();
    let mut ceilings = Vec::with_capacity(entries.len());
    for entry in entries {
        let currency =
            CurrencyCode::parse(&entry.currency_code).map_err(|_| CeilingsRefusal::BadCurrency)?;
        if entry.amount_minor < 0 {
            return Err(CeilingsRefusal::Negative);
        }
        if !seen.insert(currency) {
            return Err(CeilingsRefusal::Repeated);
        }
        ceilings.push(Money::new(currency, entry.amount_minor));
    }
    ceilings.sort_by_key(|ceiling| ceiling.currency_code);
    Ok(ceilings)
}

#[cfg(test)]
mod tests {
    use super::{
        CeilingsRefusal, DiscountCeilingEntry, MAX_DISCOUNT_CEILINGS, read_discount_ceilings,
    };
    use pos_proto::money::{CurrencyCode, Money};

    fn entry(code: &str, amount_minor: i64) -> DiscountCeilingEntry {
        DiscountCeilingEntry {
            currency_code: code.to_owned(),
            amount_minor,
        }
    }

    #[test]
    fn a_list_is_read_sorted_by_currency() {
        let read = read_discount_ceilings(&[entry("VND", 150_000), entry("INR", 25_000)]);
        assert_eq!(
            read,
            Ok(vec![
                Money::new(CurrencyCode::INR, 25_000),
                Money::new(CurrencyCode::VND, 150_000),
            ])
        );
        assert_eq!(read_discount_ceilings(&[]), Ok(Vec::new()));
        assert_eq!(
            read_discount_ceilings(&[entry("JPY", 0)]).map(|l| l.len()),
            Ok(1)
        );
    }

    #[test]
    fn a_bad_list_is_refused_with_its_reason() {
        let refused = |entries: &[DiscountCeilingEntry]| read_discount_ceilings(entries).err();
        assert_eq!(
            refused(&[entry("vnd", 1)]),
            Some(CeilingsRefusal::BadCurrency)
        );
        assert_eq!(
            refused(&[entry("DONG", 1)]),
            Some(CeilingsRefusal::BadCurrency)
        );
        assert_eq!(
            refused(&[entry("VND", -1)]),
            Some(CeilingsRefusal::Negative)
        );
        assert_eq!(
            refused(&[entry("VND", 1), entry("VND", 2)]),
            Some(CeilingsRefusal::Repeated)
        );
        let many: Vec<_> = (0..=MAX_DISCOUNT_CEILINGS)
            .map(|_| entry("VND", 1))
            .collect();
        assert_eq!(refused(&many), Some(CeilingsRefusal::TooMany));
        assert_eq!(CeilingsRefusal::Repeated.reason(), "DUPLICATE");
    }
}
