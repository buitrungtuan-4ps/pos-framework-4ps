// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Money as the guest page draws it, for the menu the cloud draws
//! ([ADR-0330](../../../../../docs/adr/0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md)
//! decision 3).
//!
//! The same string `formatMoney` in `packages/shared/format/money.js` returns, held to it by every
//! vector in `money-vectors.json`: the integer's decimal digits split at the exponent and grouped
//! with the store's marks, then the published symbol where its position is known, else the ISO code
//! before the amount with a space. Nothing is divided and no float is formed. The marks are first
//! checked as `price()` in `guest/ui.js` checks them, so a malformed published format draws as the
//! page would draw it.

use pos_proto::Money;

/// How the store writes money, as `price()` in `guest/ui.js` reads the published node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MoneyStyle {
    /// The currency's decimals (ADR-0134).
    pub(super) exponent: u8,
    decimal_separator: String,
    group_separator: String,
    digits_per_group: usize,
    currency_symbol: Option<String>,
    symbol_position: Option<String>,
}

impl MoneyStyle {
    /// The style a published `number_format` and `currency_exponent` give, each mark checked as the
    /// page checks it: one character, else `.` and `,`; a positive whole group size, else 3.
    /// `None` without both, or for an exponent the page would not trust (above 9): the cloud then
    /// draws no menu and the page draws its own.
    pub(super) fn published(
        format: Option<&serde_json::Value>,
        exponent: Option<u8>,
    ) -> Option<Self> {
        let format = format?.as_object()?;
        let exponent = exponent.filter(|exponent| *exponent <= 9)?;
        let mark = |name: &str, fallback: &str| {
            format
                .get(name)
                .and_then(serde_json::Value::as_str)
                .filter(|mark| mark.chars().count() == 1)
                .unwrap_or(fallback)
                .to_owned()
        };
        let text = |name: &str| {
            format
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        Some(Self {
            exponent,
            decimal_separator: mark("decimal_separator", "."),
            group_separator: mark("group_separator", ","),
            digits_per_group: format
                .get("digits_per_group")
                .and_then(serde_json::Value::as_u64)
                .and_then(|size| usize::try_from(size).ok())
                .filter(|size| *size > 0)
                .unwrap_or(3),
            currency_symbol: text("currency_symbol"),
            symbol_position: text("symbol_position"),
        })
    }

    /// `money` as the page draws it.
    pub(super) fn draw(&self, money: &Money) -> String {
        // `price()` writes an amount past JavaScript's safe integers as its plain digits.
        const SAFE: u64 = (1 << 53) - 1;
        if money.amount_minor.unsigned_abs() > SAFE {
            return money.amount_minor.to_string();
        }
        let body = self.number(money.amount_minor.unsigned_abs());
        let sign = if money.amount_minor < 0 { "-" } else { "" };
        let symbol = self
            .currency_symbol
            .as_deref()
            .map(str::trim)
            .unwrap_or_default();
        if !symbol.is_empty() {
            match self.symbol_position.as_deref() {
                Some("SYMBOL_POSITION_BEFORE") => return format!("{sign}{symbol}{body}"),
                Some("SYMBOL_POSITION_BEFORE_SPACED") => return format!("{sign}{symbol} {body}"),
                Some("SYMBOL_POSITION_AFTER") => return format!("{sign}{body}{symbol}"),
                Some("SYMBOL_POSITION_AFTER_SPACED") => return format!("{sign}{body} {symbol}"),
                _ => {}
            }
        }
        format!("{sign}{} {body}", money.currency_code)
    }

    /// The unsigned amount in the store's marks: `formatNumber` with no sign.
    fn number(&self, magnitude: u64) -> String {
        let places = usize::from(self.exponent);
        let digits = format!("{magnitude:0>width$}", width = places.saturating_add(1));
        let (whole, fraction) = digits.split_at(digits.len().saturating_sub(places));
        let mut grouped = String::with_capacity(digits.len().saturating_mul(2));
        for (index, digit) in whole.chars().enumerate() {
            if index > 0
                && (whole.len().saturating_sub(index)).is_multiple_of(self.digits_per_group)
            {
                grouped.push_str(&self.group_separator);
            }
            grouped.push(digit);
        }
        if places > 0 {
            grouped.push_str(&self.decimal_separator);
            grouped.push_str(fraction);
        }
        grouped
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::Money;
    use pos_proto::money::CurrencyCode;
    use serde_json::{Value, json};

    use super::MoneyStyle;

    const VECTORS: &str = include_str!("../../../../../packages/shared/format/money-vectors.json");

    /// ADR-0330 decision 3: every shared vector draws exactly as `money.js` draws it.
    #[test]
    fn every_shared_vector_draws_as_money_js_draws_it() {
        let vectors: Value = serde_json::from_str(VECTORS).expect("the vectors are JSON");
        let vectors = vectors["vectors"].as_array().expect("a list of vectors");
        assert!(vectors.len() > 20, "the vectors are read");
        for vector in vectors {
            let name = vector["name"].as_str().expect("a name");
            let exponent = vector["exponent"]
                .as_u64()
                .and_then(|e| u8::try_from(e).ok());
            let style = MoneyStyle::published(Some(&vector["format"]), exponent).expect(name);
            let money = Money {
                currency_code: CurrencyCode::parse(vector["currency_code"].as_str().expect(name))
                    .expect(name),
                amount_minor: vector["amount_minor"].as_i64().expect(name),
            };
            assert_eq!(
                style.draw(&money),
                vector["expected"].as_str().expect(name),
                "{name}"
            );
        }
    }

    #[test]
    fn a_malformed_format_falls_back_as_the_page_does_and_none_draws_nothing() {
        let style = MoneyStyle::published(
            Some(
                &json!({ "decimal_separator": "", "group_separator": "..", "digits_per_group": 0 }),
            ),
            Some(2),
        )
        .expect("a format and an exponent");
        let money = Money {
            currency_code: CurrencyCode::parse("USD").expect("a code"),
            amount_minor: 123_456,
        };
        assert_eq!(style.draw(&money), "USD 1,234.56");
        assert_eq!(MoneyStyle::published(None, Some(0)), None);
        assert_eq!(MoneyStyle::published(Some(&json!({})), None), None);
        assert_eq!(MoneyStyle::published(Some(&json!({})), Some(10)), None);
    }
}
