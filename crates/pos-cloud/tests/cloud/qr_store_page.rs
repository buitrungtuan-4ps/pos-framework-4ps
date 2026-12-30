// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /qr/s/{store_ref}/` (ADR-0330): the guest page with the store's public menu drawn in it, at
//! a signed store address that carries no table token, tagged with the JSON answer's `ETag` so the
//! page's own read can tell it drew the same menu.

use axum::http::{StatusCode, header};
use pos_cloud::qr::{TableTokenSecret, mint_store_ref, mint_table_token};
use pos_cloud::qr_http::qr_router;
use pos_fakes::FakeIntake;
use tower::ServiceExt;

use crate::{
    FakeConfigTrees, NOW_MS, clock, get, order_store, qr_table, seed_versions, tenant, text_body,
};

/// A store with QR ordering on, one dish, and the Vietnamese pack's money format.
fn document() -> serde_json::Value {
    serde_json::json!({
        "qr_ordering_enabled": true,
        "qr": { "per_table_limit": 10, "rate_window_secs": 60 },
        "locale": {
            "display_language": "vi",
            "currency_exponent": 0,
            "number_format": { "decimal_separator": ",", "group_separator": ".", "digits_per_group": 3,
                "currency_symbol": "₫", "symbol_position": "SYMBOL_POSITION_AFTER" }
        },
        "menu": { "channels": [{
            "sales_channel": "SALES_CHANNEL_QR",
            "catalog": { "items": [{
                "menu_item_id": "01HZ0000000000000000000001",
                "display_name": "Margherita <fake>",
                "display_name_translations": { "vi": "Bánh Margherita" },
                "unit_price": { "currency_code": "VND", "amount_minor": 189_000 },
                "tax_class_id": "01HZ00000000000000000000T1"
            }] }
        }] }
    })
}

fn trees(document: serde_json::Value) -> FakeConfigTrees {
    let trees = FakeConfigTrees::default();
    seed_versions(&trees, tenant(), order_store(), &[(NOW_MS, document)]);
    trees
}

fn accepting(uri: &str, language: &str) -> axum::http::Request<axum::body::Body> {
    let mut request = get(uri, None);
    request.headers_mut().insert(
        header::ACCEPT_LANGUAGE,
        axum::http::HeaderValue::from_str(language).expect("a header value"),
    );
    request
}

/// The value of `name="…"` in `html`.
fn attribute<'a>(html: &'a str, name: &str) -> &'a str {
    html.split(&format!("{name}=\""))
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_default()
}

#[tokio::test]
async fn a_store_address_answers_the_page_with_the_menu_drawn_and_tagged_as_the_json() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let store_ref = mint_store_ref(&secret, tenant(), order_store());
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let router = qr_router(secret, FakeIntake::new(), trees(document()), clock());
    let uri = format!("/qr/s/{store_ref}/");

    let response = router
        .clone()
        .oneshot(accepting(&uri, "vi-VN,vi;q=0.9"))
        .await
        .expect("route the page");
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "public, no-cache");
    assert_eq!(headers[header::VARY], "accept-language");
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap_or_default()
            .contains("script-src 'self'")
    );
    let html = text_body(response).await;
    assert!(html.contains("<html lang=\"vi\">"), "{html}");
    assert!(html.contains("<span>Bánh Margherita</span>"), "{html}");
    assert!(
        html.contains("<span class=\"muted\">189.000₫</span>"),
        "{html}"
    );
    assert!(!html.contains(&token), "no table token in the document");

    // The page's own read in the drawn language answers the tag the document carries.
    let language = attribute(&html, "data-menu-language");
    assert_eq!(language, "vi");
    let mut read = get(&format!("/v1/qr/menu?lang={language}"), None);
    read.headers_mut()
        .insert("pos-table-token", token.parse().expect("a header value"));
    let json = router
        .clone()
        .oneshot(read)
        .await
        .expect("route the menu read");
    assert_eq!(json.status(), StatusCode::OK);
    let json_tag = json.headers()[header::ETAG]
        .to_str()
        .expect("a tag")
        .replace('"', "&quot;");
    assert_eq!(attribute(&html, "data-menu-tag"), json_tag);

    // An unchanged document is revalidated, not sent again.
    let mut again = accepting(&uri, "vi-VN");
    again
        .headers_mut()
        .insert(header::IF_NONE_MATCH, headers[header::ETAG].clone());
    let again = router.oneshot(again).await.expect("route the page");
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn a_bad_reference_or_a_store_not_taking_qr_orders_answers_the_plain_shell() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let forged = mint_store_ref(
        &TableTokenSecret::new("another-secret"),
        tenant(),
        order_store(),
    );
    let store_ref = mint_store_ref(&secret, tenant(), order_store());
    let mut closed = document();
    closed["qr_ordering_enabled"] = serde_json::json!(false);
    let mut unformatted = document();
    unformatted["locale"]
        .as_object_mut()
        .expect("a locale")
        .remove("number_format");
    for (trees, reference) in [
        (trees(document()), forged.as_str()),
        (trees(document()), "not-a-reference"),
        (trees(closed), store_ref.as_str()),
        (trees(unformatted), store_ref.as_str()),
    ] {
        let router = qr_router(secret.clone(), FakeIntake::new(), trees, clock());
        let response = router
            .oneshot(get(&format!("/qr/s/{reference}/"), None))
            .await
            .expect("route the page");
        assert_eq!(response.status(), StatusCode::OK, "{reference}");
        let html = text_body(response).await;
        assert!(
            html.contains("<section id=\"menu\"></section>"),
            "{reference}: {html}"
        );
    }
}
