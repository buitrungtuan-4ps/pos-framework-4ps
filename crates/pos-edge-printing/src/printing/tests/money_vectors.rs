// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The receipt draws the same digits, marks and groups as the shared money formatter
//! ([ADR-0322](../../../../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)
//! decision 5).
//!
//! `packages/shared/format/money-vectors.json` is read by the formatter's JS tests and by this one.
//! The receipt prints the ISO code, a space and the signed figure, whatever symbol the store
//! publishes — whether the paper prints a symbol is not decided here — so each vector's
//! `expected_number` after its code is exactly the receipt's line. A vector this formatter and the
//! front ends disagree on fails one side or the other.

use super::super::MoneyStyle;
use super::super::blocks::format_money;
use pos_proto::locale::PublishedNumberFormat;
use pos_proto::money::{CurrencyCode, Money};

const VECTORS: &str = include_str!("../../../../../packages/shared/format/money-vectors.json");

#[test]
fn the_receipt_draws_every_shared_vector_s_figure_after_its_iso_code() {
    let document: serde_json::Value = serde_json::from_str(VECTORS).expect("the vectors parse");
    let vectors = document["vectors"].as_array().expect("a vector list");
    assert!(!vectors.is_empty(), "the vector file names no vectors");
    for vector in vectors {
        let name = vector["name"].as_str().expect("a name");
        let code = vector["currency_code"].as_str().expect("a currency code");
        let amount = vector["amount_minor"].as_i64().expect("an integer amount");
        let exponent = vector["exponent"]
            .as_u64()
            .and_then(|exponent| u8::try_from(exponent).ok())
            .expect("an exponent");
        let format: PublishedNumberFormat =
            serde_json::from_value(vector["format"].clone()).expect("a number format");
        let style = MoneyStyle {
            exponent,
            format: format.validate().expect("a usable number format"),
        };
        let currency = CurrencyCode::parse(code).expect("an ISO 4217 code");
        let expected = vector["expected_number"].as_str().expect("a figure");
        assert_eq!(
            format_money(Money::new(currency, amount), &style),
            format!("{code} {expected}"),
            "{name}"
        );
    }
}
