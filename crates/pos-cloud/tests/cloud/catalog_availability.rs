// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A placement's availability windows, dayparts
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 3): authored on the placement, kept by an older console's edit, refused when malformed,
//! and published on the item's entry only to a store whose edge reads them.

use axum::http::StatusCode;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::catalog_publish::{catalog_publish_app_releasing, publish_menu_prerequisites};
use crate::{
    FakeCatalog, FakeConfigTrees, admin_cookie, get_with_cookie, json_body, post_with_cookie,
    provisioned_admin, put_with_etag, ulid_text,
};

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one placement authored, refused, edited twice and published, each step reading what \
              the one before left; split, each would author the same menu"
)]
async fn a_placements_windows_are_authored_kept_and_published_to_a_store_that_reads_them() {
    let releases = pos_cloud_config::package_pin::InMemoryReleases::new();
    let router = catalog_publish_app_releasing(
        provisioned_admin(),
        FakeCatalog::default(),
        FakeConfigTrees::default(),
        releases.clone(),
    );
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let store = ulid_text(2);
    let post = |path: String, body: serde_json::Value| {
        router
            .clone()
            .oneshot(post_with_cookie(&path, &body, &cookie))
    };
    let item = json_body(
        post(
            "/admin/catalog/items".to_owned(),
            serde_json::json!({ "tenant_id": tenant, "name": "Pho", "tax_class_id": ulid_text(7) }),
        )
        .await
        .expect("route"),
    )
    .await["menu_item_id"]
        .as_str()
        .expect("an item id")
        .to_owned();
    let menu_id = json_body(
        post(
            "/admin/catalog/menus".to_owned(),
            serde_json::json!({ "tenant_id": tenant, "name": "Standard" }),
        )
        .await
        .expect("route"),
    )
    .await["menu_id"]
        .as_str()
        .expect("a menu id")
        .to_owned();
    let placements = format!("/admin/catalog/menus/{menu_id}/placements");
    let breakfast = serde_json::json!([{ "days": 127, "start_minute": 360, "end_minute": 660 }]);
    let body = |availability: Option<serde_json::Value>| {
        let mut body = serde_json::json!({
            "menu_id": menu_id, "menu_item_id": item, "tenant_id": tenant, "available": true,
            "prices": [{ "sales_channel": "SALES_CHANNEL_DINE_IN", "unit_price": { "currency_code": "VND", "amount_minor": 60_000 } }],
        });
        if let (Some(fields), Some(windows)) = (body.as_object_mut(), availability) {
            fields.insert("availability".to_owned(), windows);
        }
        body
    };

    // A window that starts and ends at the same minute is refused.
    let refused = post(
        placements.clone(),
        body(Some(
            serde_json::json!([{ "days": 1, "start_minute": 600, "end_minute": 600 }]),
        )),
    )
    .await
    .expect("route");
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let created = post(placements.clone(), body(Some(breakfast.clone())))
        .await
        .expect("route");
    assert_eq!(created.status(), StatusCode::CREATED);
    let etag = created
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("an etag")
        .trim_matches('"')
        .to_owned();
    assert_eq!(json_body(created).await["availability"], breakfast);

    // An older console's edit names no windows: the placement keeps them.
    let one = format!("{placements}/{item}");
    let kept = router
        .clone()
        .oneshot(put_with_etag(&one, &body(None), &cookie, &etag))
        .await
        .expect("route");
    assert_eq!(kept.status(), StatusCode::OK);
    let etag = kept
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("an etag")
        .trim_matches('"')
        .to_owned();
    assert_eq!(json_body(kept).await["availability"], breakfast);

    // The menu is held back from a store whose edge does not read windows, then published.
    publish_menu_prerequisites(&router, &cookie, &tenant, &store).await;
    let publish = || {
        post(
            "/admin/catalog/publish".to_owned(),
            serde_json::json!({ "tenant_id": tenant, "store_id": store, "menu_id": menu_id }),
        )
    };
    let tenant_id = TenantId::new(Ulid::from_u128(1));
    let store_id = StoreId::new(Ulid::from_u128(2));
    releases.report(tenant_id, store_id, "0.14.1");
    assert_eq!(
        publish().await.expect("route").status(),
        StatusCode::CONFLICT
    );
    releases.report(tenant_id, store_id, "0.15.0");
    assert_eq!(publish().await.expect("route").status(), StatusCode::OK);
    let effective = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/stores/{store}/config?tenant_id={tenant}"),
                &cookie,
            ))
            .await
            .expect("route"),
    )
    .await;
    assert!(
        effective
            .to_string()
            .contains(r#""availability":[{"days":127,"#),
        "the entry carries its windows: {effective}"
    );

    // An empty list clears them.
    let cleared = router
        .clone()
        .oneshot(put_with_etag(
            &one,
            &body(Some(serde_json::json!([]))),
            &cookie,
            &etag,
        ))
        .await
        .expect("route");
    assert_eq!(cleared.status(), StatusCode::OK);
    assert!(json_body(cleared).await.get("availability").is_none());
}
