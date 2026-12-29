// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Countries and locales (`/admin/countries`, `/admin/locales`): read-only master data (ADR-0074).

use axum::http::StatusCode;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use tower::ServiceExt;

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, admin_cookie, app_all, clock,
    get, get_with_cookie, json_body, provisioned_admin,
};

fn country_app(admin: FakeAdmin) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::country_router(
        &pos_cloud::countries::registry(),
        admin,
        clock(),
    ))
}

#[tokio::test]
async fn countries_and_locales_are_read_only_master_data() {
    let router = country_app(provisioned_admin());
    let cookie = admin_cookie(&router).await;

    // The default build compiles in the reference module, so the catalogue is non-empty.
    let countries = router
        .clone()
        .oneshot(get_with_cookie("/admin/countries", &cookie))
        .await
        .expect("route countries");
    assert_eq!(countries.status(), StatusCode::OK);
    let body = json_body(countries).await;
    let list = body.as_array().expect("array");
    assert!(
        !list.is_empty(),
        "the reference country module is compiled in"
    );
    assert!(
        list.iter()
            .all(|country| country["currency_code"].is_string()),
        "each country carries a currency"
    );

    // `en` is always in the locale catalogue (the enforced fallback).
    let locales = router
        .clone()
        .oneshot(get_with_cookie("/admin/locales", &cookie))
        .await
        .expect("route locales");
    assert_eq!(locales.status(), StatusCode::OK);
    let langs = json_body(locales).await;
    assert!(
        langs
            .as_array()
            .expect("array")
            .iter()
            .any(|lang| lang == "en"),
        "en is the enforced fallback locale"
    );

    // Read-only master data still requires a session.
    let anon = router
        .oneshot(get("/admin/countries", None))
        .await
        .expect("route anon");
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_country_lists_the_settings_its_pack_gives_a_new_store() {
    // ADR-0183 decision 4: Store settings offers a pack's setting defaults when the country is
    // chosen, so the catalogue has to carry them — Vietnam's 20,000 ₫ over/short threshold.
    let router = country_app(provisioned_admin());
    let cookie = admin_cookie(&router).await;
    let body = json_body(
        router
            .oneshot(get_with_cookie("/admin/countries", &cookie))
            .await
            .expect("route countries"),
    )
    .await;
    let list = body.as_array().expect("array");
    let vietnam = list
        .iter()
        .find(|country| country["code"] == "VN")
        .expect("the Vietnam pack is compiled in");
    assert_eq!(
        vietnam["setting_defaults"],
        serde_json::json!([
            { "setting_key": "shift.variance_reason_minor", "value": 20_000 },
            // ADR-0229 decision 1: the owner's seed, an e-invoice issued with every settle.
            { "setting_key": "einvoice.issue_moment", "value": "EINVOICE_ISSUE_MOMENT_IMMEDIATE" },
            // ADR-0240 decision 4: the cloud gives each new box its own symbol.
            {
                "setting_key": "einvoice.symbol_allocation",
                "value": "EINVOICE_SYMBOL_ALLOCATION_AUTOMATIC",
            },
        ]),
    );
    assert!(
        list.iter()
            .all(|country| country["setting_defaults"].is_array()),
        "a pack that gives none lists an empty array"
    );
}

#[tokio::test]
async fn a_country_lists_the_receipt_sections_its_law_requires() {
    // ADR-0207 decision 3: the console's receipt template editor does not offer to turn off a
    // section a country requires, so the catalogue carries them — Vietnam's modifiers, none for
    // the reference country.
    let router = country_app(provisioned_admin());
    let cookie = admin_cookie(&router).await;
    let body = json_body(
        router
            .oneshot(get_with_cookie("/admin/countries", &cookie))
            .await
            .expect("route countries"),
    )
    .await;
    let list = body.as_array().expect("array");
    let required = |code: &str| {
        list.iter()
            .find(|country| country["code"] == code)
            .map(|country| country["receipt_required_sections"].clone())
    };
    assert_eq!(
        required("VN"),
        Some(serde_json::json!(["RECEIPT_SECTION_MODIFIERS"]))
    );
    assert_eq!(required("ZZ"), Some(serde_json::json!([])));
}

#[tokio::test]
async fn a_country_names_its_tax_caption_timezone_and_whether_it_has_symbols() {
    // ADR-0269: the console shows a country's own content from its pack, so the catalogue carries
    // the caption, the civil time and the symbol rule. The reference country names none of them,
    // which the console reads as "nothing to show", never as Vietnam's.
    let router = country_app(provisioned_admin());
    let cookie = admin_cookie(&router).await;
    let body = json_body(
        router
            .oneshot(get_with_cookie("/admin/countries", &cookie))
            .await
            .expect("route countries"),
    )
    .await;
    let list = body.as_array().expect("array");
    let country = |code: &str| {
        list.iter()
            .find(|country| country["code"] == code)
            .cloned()
            .unwrap_or_else(|| panic!("{code} is compiled in"))
    };
    let vn = country("VN");
    assert_eq!(vn["tax_registration_label"], "MST");
    assert_eq!(vn["timezone"], "Asia/Ho_Chi_Minh");
    assert_eq!(vn["einvoice_symbols"], true);
    let jp = country("JP");
    assert_eq!(jp["tax_registration_label"], "登録番号");
    assert_eq!(jp["timezone"], "Asia/Tokyo");
    assert_eq!(jp["einvoice_symbols"], false);
    let zz = country("ZZ");
    assert!(zz.get("tax_registration_label").is_none(), "got {zz}");
    assert!(zz.get("timezone").is_none(), "got {zz}");
    assert_eq!(zz["einvoice_symbols"], false);
}

#[tokio::test]
async fn a_country_lists_the_starter_its_pack_gives_a_new_store() {
    // ADR-0375: the wizard offers what the pack states, in every language the pack writes it in,
    // at the standing rate only, and says when the law also grants a rate for a time.
    let router = country_app(provisioned_admin());
    let cookie = admin_cookie(&router).await;
    let body = json_body(
        router
            .oneshot(get_with_cookie("/admin/countries", &cookie))
            .await
            .expect("route countries"),
    )
    .await;
    let list = body.as_array().expect("array");
    let starter = |code: &str| {
        list.iter()
            .find(|country| country["code"] == code)
            .map(|country| country["starter"].clone())
            .unwrap_or_else(|| panic!("{code} is compiled in"))
    };
    let vietnam = starter("VN");
    assert_eq!(
        vietnam["tax_classes"],
        serde_json::json!([{
            "name": { "en": "VAT 10%", "translations": { "ja": "VAT 10%", "vi": "Thuế GTGT 10%" } },
            "rate_bps": 1_000,
        }])
    );
    assert_eq!(vietnam["has_dated_rate"], true);
    assert_eq!(
        vietnam["reason_codes"][0],
        serde_json::json!({
            "code": "WRONG_ORDER",
            "name": {
                "en": "Ordered by mistake",
                "translations": { "ja": "注文間違い", "vi": "Gọi nhầm món" },
            },
            "applies_to": ["REASON_ACTION_VOID_LINE", "REASON_ACTION_VOID_BILL"],
        })
    );
    assert_eq!(vietnam["stations"][0]["en"], "Kitchen");
    assert_eq!(
        starter("ZZ"),
        serde_json::json!({
            "tax_classes": [], "reason_codes": [], "stations": [], "has_dated_rate": false,
        }),
        "a pack that states none lists empty ones"
    );
}
