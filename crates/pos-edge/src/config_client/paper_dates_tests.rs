// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The date a store's paper carries, from its published locale.

use super::session_from_config;
use crate::app::EdgeSession;

/// ADR-0370: paper takes the published form, a receipt only once it is confirmed, and a form
/// this release cannot write leaves `YYYY-MM-DD`.
#[test]
fn paper_is_dated_as_the_country_writes_it() {
    let written = |format: serde_json::Value| {
        let store = session_from_config(
            &EdgeSession::bootstrap(),
            &serde_json::json!({ "locale": {
                "currency_code": "VND",
                "timezone": "Asia/Ho_Chi_Minh",
                "cutoff_hour": 4,
                "date_format": format,
            }}),
        );
        assert_eq!(
            store.currency.as_str(),
            "VND",
            "the rest of the node applies"
        );
        let at = "2026-12-28T12:05:00Z".parse().expect("an instant");
        (
            store.written_time(at).expect("a time"),
            store.invoice_written_time(at).expect("a time"),
        )
    };
    let form = |order: &str, separator: &str, confirmed: bool| {
        serde_json::json!({
            "date_order": order, "separator": separator, "invoice_confirmed": confirmed
        })
    };
    let iso = "2026-12-28 19:05".to_owned();
    let vietnam = "28/12/2026 19:05".to_owned();
    assert_eq!(
        written(form("DATE_ORDER_DMY", "/", false)),
        (vietnam.clone(), iso.clone())
    );
    assert_eq!(
        written(form("DATE_ORDER_DMY", "/", true)),
        (vietnam.clone(), vietnam)
    );
    for unwritable in [
        serde_json::Value::Null,
        form("DATE_ORDER_LATER", "/", true),
        form("DATE_ORDER_DMY", " ", true),
        form("DATE_ORDER_DMY", "//", true),
    ] {
        assert_eq!(
            written(unwritable.clone()),
            (iso.clone(), iso.clone()),
            "{unwritable}"
        );
    }
}
