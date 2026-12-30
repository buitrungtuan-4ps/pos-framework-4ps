// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The demo store's two-decimal profile: the same store selling in dollars, so the browser gate can
//! follow an amount from what is typed to the cents the store holds. Every other profile sells in
//! đồng, which has no decimals and so hides an amount that is out by a hundred.

/// Whether this demo store sells in dollars: `POS_DEMO_PROFILE=dollars`.
fn dollars() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("dollars"))
}

/// On its own profile, turns the whole document into a dollar store's, with a float of $200.00 and an
/// open count.
pub(super) fn publish_on_its_profile(document: &mut serde_json::Value) {
    if dollars() {
        in_dollars(document);
    }
}

/// Every price keeps its minor units, so the 89,000₫ salad costs $890.00.
pub(super) fn in_dollars(document: &mut serde_json::Value) {
    priced_in_dollars(document);
    if let Some(object) = document.as_object_mut() {
        object.insert(
            "locale".to_owned(),
            serde_json::json!({
                "currency_code": "USD",
                "currency_exponent": 2,
                "timezone": "America/New_York",
                "cutoff_hour": 4,
                "number_format": {
                    "decimal_separator": ".",
                    "group_separator": ",",
                    "digits_per_group": 3,
                    "currency_symbol": "$",
                    "symbol_position": "SYMBOL_POSITION_BEFORE",
                },
            }),
        );
        object.insert(
            "shift".to_owned(),
            serde_json::json!({ "opening_float_minor": 20_000, "blind_close": false }),
        );
    }
}

fn priced_in_dollars(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) if text == "VND" => "USD".clone_into(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(priced_in_dollars),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(priced_in_dollars),
        _ => {}
    }
}
