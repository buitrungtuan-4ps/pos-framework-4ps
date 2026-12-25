// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The currency symbol and its position reach the store's session from the published `locale`
//! node, and leave it again in the shape `GET /api/locale` serves
//! ([ADR-0322](../../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)).
//!
//! `GET /api/locale` answers `session.number_format` as it is, so the session is where the edge's
//! half of the decision is held: a node that names a symbol gives the till one, and a node from a
//! cloud that predates the fields gives it the ISO-code fallback rather than a guess.

use pos_edge::EdgeSession;
use pos_edge::config_client::session_from_config;
use pos_proto::locale::SymbolPosition;
use serde_json::json;

fn vietnamese_node(format: &serde_json::Value) -> serde_json::Value {
    json!({ "locale": {
        "currency_code": "VND",
        "timezone": "Asia/Ho_Chi_Minh",
        "cutoff_hour": 4,
        "number_format": format,
    }})
}

#[test]
fn a_published_symbol_reaches_the_session_and_is_served_as_published() {
    let session = session_from_config(
        &EdgeSession::bootstrap(),
        &vietnamese_node(&json!({
            "decimal_separator": ",",
            "group_separator": ".",
            "digits_per_group": 3,
            "currency_symbol": "₫",
            "symbol_position": "SYMBOL_POSITION_AFTER",
        })),
    );
    assert_eq!(
        session.number_format.symbol_placement(),
        Some(("₫", SymbolPosition::After))
    );
    let served = serde_json::to_value(&session.number_format).expect("serialise");
    assert_eq!(
        served
            .get("currency_symbol")
            .and_then(serde_json::Value::as_str),
        Some("₫")
    );
    assert_eq!(
        served
            .get("symbol_position")
            .and_then(serde_json::Value::as_str),
        Some("SYMBOL_POSITION_AFTER")
    );
}

#[test]
fn a_node_from_an_older_cloud_falls_back_to_the_iso_code_and_serves_no_symbol() {
    let session = session_from_config(
        &EdgeSession::bootstrap(),
        &vietnamese_node(&json!({
            "decimal_separator": ",",
            "group_separator": ".",
            "digits_per_group": 3,
        })),
    );
    assert_eq!(session.number_format.group_separator, '.');
    assert_eq!(session.number_format.symbol_placement(), None);
    let served = serde_json::to_value(&session.number_format).expect("serialise");
    assert!(served.get("currency_symbol").is_none(), "{served}");
    assert!(served.get("symbol_position").is_none(), "{served}");
}
