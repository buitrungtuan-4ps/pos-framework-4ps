// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The per-store config publishes: tax, the store profile, locale, event retention and origins
//! (ADR-0074, ADR-0106, ADR-0145, ADR-0111).

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::{AuditRecorder, AuditSink, NoopAuditRecorder};
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::einvoice::symbols::InMemorySymbolLedger;
use pos_cloud::tax::TaxRateEntry;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::TaxClassId;
use pos_proto::locale::TaxRate;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeAdmin, FakeAudit, FakeConfigTrees, FakeKeys, FakeRollups, FakeTaxRates, FakeWebhooks,
    admin_cookie, app_all, clock, get_with_cookie, json_body, post_with_cookie, provisioned_admin,
    put_with_cookie, role_session_cookie, store_id, tenant,
};

fn tax_publish_app(
    admin: FakeAdmin,
    tax_rates: FakeTaxRates,
    config_trees: FakeConfigTrees,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::config_tax_router(
        tax_rates,
        config_trees,
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

#[tokio::test]
async fn tax_publish_writes_the_tax_node_onto_the_store_layer() {
    let tax_rates = FakeTaxRates::default();
    let class = TaxClassId::new(Ulid::from_u128(7));
    tax_rates.rows.lock().expect("lock").push((
        tenant(),
        TaxRateEntry::new(class, SalesChannel::DineIn, TaxRate::from_percent(10)),
    ));
    let config_trees = FakeConfigTrees::default();
    let router = tax_publish_app(provisioned_admin(), tax_rates, config_trees.clone());
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let store_ulid = store_id().as_ulid().to_string();

    let published = router
        .oneshot(put_with_cookie(
            "/admin/config/tax",
            &serde_json::json!({ "tenant_id": tenant_ulid, "store_id": store_ulid }),
            &cookie,
        ))
        .await
        .expect("route tax publish");
    assert_eq!(published.status(), StatusCode::OK);

    // The store's Store config layer (index 2) now carries the `tax` node — the serialized rate table.
    let state = config_trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    let tax = &state.record.layers[2]["tax"];
    assert!(tax.is_array(), "the tax node is the serialized rate table");
    assert_eq!(tax.as_array().expect("array").len(), 1);
}

fn locale_publish_app(admin: FakeAdmin, config_trees: FakeConfigTrees) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::config_locale_router(
        &pos_cloud::countries::registry(),
        (config_trees, None),
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

fn store_profile_app(admin: FakeAdmin, config_trees: FakeConfigTrees) -> axum::Router {
    store_profile_app_with(admin, config_trees, Arc::new(NoopAuditRecorder))
}

/// [`store_profile_app`], recording to `audit`.
fn store_profile_app_with(
    admin: FakeAdmin,
    config_trees: FakeConfigTrees,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::config_store_profile_router(
        config_trees,
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        audit,
        Arc::new(pos_country::country_registry! { pos_country_jp::Japan }),
    ))
}

/// The store's registered identity reaches the `store_profile` node, and a registration number that
/// is not the shape the country issues is refused before it can reach an invoice
/// ([ADR-0106](../../../../docs/adr/0106-the-store-is-a-legal-person.md)).
#[tokio::test]
async fn a_store_profile_publish_writes_the_node_and_checks_the_registration_shape() {
    let config_trees = FakeConfigTrees::default();
    let router = store_profile_app(provisioned_admin(), config_trees.clone());
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let store_ulid = store_id().as_ulid().to_string();

    let published = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/store-profile",
            &serde_json::json!({
                "tenant_id": tenant_ulid,
                "store_id": store_ulid,
                "legal_name": "Demo Pizza Japan K.K.",
                "trading_name": "Demo Pizza Ginza",
                "address_lines": ["中央区銀座 1-2-3", "   "],
                "tax_registration_number": "T1234567890123",
                "tax_registration_label": "登録番号",
                "country_code": "JP",
            }),
            &cookie,
        ))
        .await
        .expect("route the profile publish");
    assert_eq!(published.status(), StatusCode::OK);

    let state = config_trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    let profile = &state.record.layers[2]["store_profile"];
    assert_eq!(profile["trading_name"], "Demo Pizza Ginza");
    assert_eq!(
        profile["address_lines"],
        serde_json::json!(["中央区銀座 1-2-3"]),
        "a blank line is dropped rather than printed on every receipt"
    );
    assert_eq!(profile["tax_registration_label"], "登録番号");

    // `T` and thirteen digits is Japan's shape; twelve is a typo that would otherwise reach a
    // qualified invoice, where it stops the buyer claiming input tax.
    let typo = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/store-profile",
            &serde_json::json!({
                "tenant_id": tenant_ulid,
                "store_id": store_ulid,
                "legal_name": "Demo Pizza Japan K.K.",
                "tax_registration_number": "T123456789012",
                "country_code": "JP",
            }),
            &cookie,
        ))
        .await
        .expect("route the typo");
    assert_eq!(typo.status(), StatusCode::BAD_REQUEST);

    // A country this cloud does not carry stores the number unchecked rather than refusing: a fork
    // serving a market it has not written a pack for must still be able to provision a store.
    let unknown_country = router
        .oneshot(put_with_cookie(
            "/admin/config/store-profile",
            &serde_json::json!({
                "tenant_id": tenant_ulid,
                "store_id": store_ulid,
                "legal_name": "Demo Pizza Bangkok",
                "tax_registration_number": "anything at all",
                "country_code": "TH",
            }),
            &cookie,
        ))
        .await
        .expect("route the unknown country");
    assert_eq!(unknown_country.status(), StatusCode::OK);
}

/// The node an edge actually receives says how many decimals the store's currency has
/// ([ADR-0134](../../../../docs/adr/0134-a-currency-says-how-many-decimals-it-has.md)).
///
/// Through the route rather than through `checked_locale_node`, because the value comes from the
/// compiled country registry the *router* is handed: a builder unit test passes just as happily
/// against a state wired with an empty map, and the wiring is half of what was missing.
///
/// The rupee is the case worth writing. Vietnam's exponent is zero and so is the edge session's
/// bootstrap, so a VND store cannot tell a published answer from an absent one — which is why the
/// gap survived two releases of work that depended on it.
#[tokio::test]
async fn a_locale_publish_tells_the_store_how_many_decimals_its_currency_has() {
    let config_trees = FakeConfigTrees::default();
    let router = locale_publish_app(provisioned_admin(), config_trees.clone());
    let cookie = admin_cookie(&router).await;

    let published = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/locale",
            &serde_json::json!({
                "tenant_id": tenant().as_ulid().to_string(),
                "store_id": store_id().as_ulid().to_string(),
                "country_code": "IN",
                "currency_code": "INR",
                "timezone": "Asia/Kolkata",
                "cutoff_hour": 4,
                "prices_include_tax": true,
            }),
            &cookie,
        ))
        .await
        .expect("route locale publish");
    assert_eq!(published.status(), StatusCode::OK);

    let state = config_trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    assert_eq!(
        state.record.layers[2]["locale"]["currency_exponent"], 2,
        "without this the edge keeps its bootstrap zero, `GET /api/locale` serves that zero as an \
         answer, and an Indian store prints `INR 26145` on a tax invoice"
    );
    assert_eq!(
        state.record.layers[2]["locale"]["default_retention_days"], 365,
        "the store's retention period travels on the same node and from the same registry \
         (ADR-0107), so the wiring that carries one carries both"
    );
}

#[tokio::test]
async fn locale_publish_validates_and_writes_the_locale_node() {
    let config_trees = FakeConfigTrees::default();
    let router = locale_publish_app(provisioned_admin(), config_trees.clone());
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let store_ulid = store_id().as_ulid().to_string();

    let ok = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/locale",
            &serde_json::json!({
                "tenant_id": tenant_ulid,
                "store_id": store_ulid,
                // Required since ADR-0114: this is the country a hosted store's region is compared
                // against, and it belongs beside the currency and timezone below rather than
                // anywhere new. Lower case in, upper case out.
                "country_code": "vn",
                "currency_code": "VND",
                "timezone": "Asia/Ho_Chi_Minh",
                "cutoff_hour": 4,
            }),
            &cookie,
        ))
        .await
        .expect("route locale publish");
    assert_eq!(ok.status(), StatusCode::OK);
    let state = config_trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    assert_eq!(
        state.record.layers[2]["locale"]["timezone"],
        "Asia/Ho_Chi_Minh"
    );
    assert_eq!(state.record.layers[2]["locale"]["currency_code"], "VND");
    assert_eq!(
        state.record.layers[2]["locale"]["country_code"], "VN",
        "normalised on the way in, so the fleet console's comparison is an equality test"
    );

    // A malformed IANA timezone is a 400, validated before anything is written.
    let bad = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/locale",
            &serde_json::json!({
                "tenant_id": tenant_ulid,
                "store_id": store_ulid,
                "country_code": "VN",
                "currency_code": "VND",
                "timezone": "Nowhere/Nope",
                "cutoff_hour": 4,
            }),
            &cookie,
        ))
        .await
        .expect("route bad timezone");
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    // A publish that names no country is refused by name (ADR-0114). Absent and malformed answer
    // the *same* refusal, on the AIP-193 envelope: the field defaults to the empty string rather
    // than being a bare required field, because a missing field would otherwise be axum's own `422`
    // with a plain body, off the envelope every other `/admin` refusal uses.
    for country in [serde_json::Value::Null, serde_json::json!("Vietnam")] {
        let mut body = serde_json::json!({
            "tenant_id": tenant_ulid,
            "store_id": store_ulid,
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": 4,
        });
        if !country.is_null() {
            body["country_code"] = country.clone();
        }
        let refused = router
            .clone()
            .oneshot(put_with_cookie("/admin/config/locale", &body, &cookie))
            .await
            .expect("route the countryless publish");
        assert_eq!(
            refused.status(),
            StatusCode::BAD_REQUEST,
            "a store must say which country it is in: {country}"
        );
        let payload = json_body(refused).await;
        assert_eq!(payload["error"]["details"][0]["field"], "country_code");
    }
}

/// A store whose heartbeat said which countries its release carries is not given another (ADR-0390 decision 3);
/// it keeps taking the rest of its locale under the country it has, and a store that has said nothing, one not
/// yet installed, takes any.
#[tokio::test]
async fn a_country_the_stores_release_lacks_is_not_published() {
    let trees = FakeConfigTrees::default();
    let router = locale_publish_app(provisioned_admin(), trees.clone());
    let cookie = admin_cookie(&router).await;
    let publish = |country: &str, currency: &str, cutoff: u8| {
        let body = serde_json::json!({
            "tenant_id": tenant().to_string(),
            "store_id": store_id().to_string(),
            "country_code": country,
            "currency_code": currency,
            "timezone": "Asia/Tokyo",
            "cutoff_hour": cutoff,
        });
        let request = put_with_cookie("/admin/config/locale", &body, &cookie);
        let router = router.clone();
        async move { router.oneshot(request).await.expect("route the publish") }
    };
    assert_eq!(publish("VN", "VND", 4).await.status(), StatusCode::OK);

    let carries = |codes: &[&str]| {
        let beat = pos_cloud::config_tree::CountryBeat {
            published: Some("VN".to_owned()),
            carried: codes.iter().map(|&code| code.to_owned()).collect(),
        };
        let mut countries = trees.countries.lock().expect("lock");
        countries.insert((tenant(), store_id()), beat);
    };
    carries(&[]);
    let refused = publish("JP", "JPY", 4).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let payload = json_body(refused).await;
    assert_eq!(
        payload["error"]["details"][0]["reason"],
        "COUNTRY_NOT_CARRIED"
    );
    assert_eq!(
        publish("VN", "VND", 5).await.status(),
        StatusCode::OK,
        "the country it already has"
    );
    carries(&["JP", "VN"]);
    assert_eq!(publish("JP", "JPY", 4).await.status(), StatusCode::OK);
}

/// How long a store keeps its events is read here as the store runs it, and written as a setting: the old
/// write answers where, whatever the figure, and changes nothing (ADR-0374 decision 4).
#[tokio::test]
async fn a_store_s_event_retention_is_read_here_and_written_on_settings() {
    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    ))
    .merge(http::config_channels_router(
        trees.clone(),
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ));
    let cookie = admin_cookie(&router).await;
    let node = serde_json::json!({ "event_log_days": 120 });
    pos_cloud_config::publish::publish_config_nodes(
        &trees,
        &clock(),
        tenant(),
        store_id(),
        pos_cloud::config_tree::ConfigLevel::Tenant,
        vec![("retention".to_owned(), node.clone())],
    )
    .await
    .expect("publishes");

    for days in [45, 120, 70_000] {
        let body = serde_json::json!({
            "tenant_id": tenant().to_string(),
            "store_id": store_id().to_string(),
            "event_log_days": days,
        });
        let refused = router
            .clone()
            .oneshot(put_with_cookie("/admin/config/retention", &body, &cookie))
            .await
            .expect("route the write");
        assert_eq!(refused.status(), StatusCode::CONFLICT, "{days}");
        let body = json_body(refused).await;
        assert_eq!(body["error"]["details"][0]["reason"], "WRITTEN_ON_SETTINGS");
    }
    let uri = format!(
        "/admin/config/retention?tenant_id={}&store_id={}",
        tenant(),
        store_id()
    );
    let read = router
        .oneshot(get_with_cookie(&uri, &cookie))
        .await
        .expect("route the read");
    assert_eq!(json_body(read).await, node);
}

/// The cloud's bounds on `event_log_days` are the edge's: both take them from the `retention`
/// node's type in `pos-proto`, and this pins the numbers.
#[test]
fn the_cloud_bounds_event_retention_as_the_edge_does() {
    assert_eq!(http::EVENT_LOG_DAYS, 30..=3650);
}

/// A store's `origins` node is authored here and refused here, by the very rule the edge applies
/// ([ADR-0111](../../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)).
///
/// The node is the only writer for a list the edge reads on the front of every request. Two things
/// have to hold for that to be worth anything: what the console saves is the shape the edge parses,
/// and what the edge would refuse the console refuses first. The second is the one that bites — a
/// cloud that stored `https://*.example.com` would leave an operator looking at a saved allow-list
/// their edge had silently thrown away whole.
#[tokio::test]
async fn a_store_publishes_the_origins_its_edge_will_answer() {
    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    ))
    .merge(http::config_channels_router(
        trees,
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ));
    let cookie = admin_cookie(&router).await;
    let scope = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id().as_ulid().to_string(),
    });

    // A store that has never published one reads `null` — distinct from an empty list, which is a
    // person deliberately withdrawing every second origin.
    let before = router
        .clone()
        .oneshot(get_with_cookie(
            &format!(
                "/admin/config/origins?tenant_id={}&store_id={}",
                tenant().as_ulid(),
                store_id().as_ulid()
            ),
            &cookie,
        ))
        .await
        .expect("route the read");
    assert_eq!(before.status(), StatusCode::OK);
    assert!(json_body(before).await.is_null());

    // A valid publish stores the `{ "allowed": [...] }` shape the edge's `apply_origins` reads.
    let mut body = scope.clone();
    body["allowed"] = serde_json::json!(["https://shell.example.com", "http://localhost:1420"]);
    let published = router
        .clone()
        .oneshot(put_with_cookie("/admin/config/origins", &body, &cookie))
        .await
        .expect("route the publish");
    assert_eq!(published.status(), StatusCode::OK);

    let read = router
        .clone()
        .oneshot(get_with_cookie(
            &format!(
                "/admin/config/origins?tenant_id={}&store_id={}",
                tenant().as_ulid(),
                store_id().as_ulid()
            ),
            &cookie,
        ))
        .await
        .expect("route the read");
    assert_eq!(
        json_body(read).await,
        serde_json::json!({
            "allowed": ["https://shell.example.com", "http://localhost:1420"]
        })
    );

    // A wildcard is refused at authoring time, naming the entry and the rule — not stored for an
    // edge to throw away in a log line nobody reads.
    let mut wildcard = scope.clone();
    wildcard["allowed"] = serde_json::json!(["https://*.example.com"]);
    let refused = router
        .clone()
        .oneshot(put_with_cookie("/admin/config/origins", &wildcard, &cookie))
        .await
        .expect("route the publish");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let message = json_body(refused).await["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        message.contains("https://*.example.com"),
        "the refusal must name the entry the operator typed: {message}"
    );

    // And the refusal changed nothing: the previously published list still stands.
    let after = router
        .oneshot(get_with_cookie(
            &format!(
                "/admin/config/origins?tenant_id={}&store_id={}",
                tenant().as_ulid(),
                store_id().as_ulid()
            ),
            &cookie,
        ))
        .await
        .expect("route the read");
    assert_eq!(
        json_body(after).await,
        serde_json::json!({
            "allowed": ["https://shell.example.com", "http://localhost:1420"]
        })
    );
}

// --- pinned before `admin_publish_store_profile` is split (ADR-0170 decision 7) ------------------

/// A store profile is trimmed field by field, written, answered with its version and recorded as
/// published. A blank optional field is absent rather than printed, and a number with no country is
/// stored unchecked.
#[tokio::test]
async fn a_store_profile_is_trimmed_written_answered_and_recorded_as_published() {
    let config_trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = store_profile_app_with(
        provisioned_admin(),
        config_trees.clone(),
        Arc::new(AuditSink::new(audit.clone())),
    );
    let cookie = admin_cookie(&router).await;
    let published = router
        .oneshot(put_with_cookie(
            "/admin/config/store-profile",
            &serde_json::json!({
                "tenant_id": tenant().as_ulid().to_string(),
                "store_id": store_id().as_ulid().to_string(),
                "legal_name": "  Demo Pizza K.K.  ",
                "trading_name": "   ",
                "address_lines": [" 1-2-3 Ginza ", ""],
                "tax_registration_number": " anything ",
                "tax_registration_label": "",
                "contact_lines": [" 03-0000-0000 ", "  "],
                "footer_lines": ["", " Thank you "],
            }),
            &cookie,
        ))
        .await
        .expect("route the profile publish");
    assert_eq!(published.status(), StatusCode::OK);
    let version = json_body(published).await["config_version_id"]
        .as_str()
        .expect("a version")
        .to_owned();

    let state = config_trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    let profile = state.record.layers[2]["store_profile"].clone();
    assert_eq!(profile["legal_name"], "Demo Pizza K.K.");
    assert!(
        profile
            .get("trading_name")
            .is_none_or(serde_json::Value::is_null)
    );
    assert!(
        profile
            .get("tax_registration_label")
            .is_none_or(serde_json::Value::is_null)
    );
    assert_eq!(profile["address_lines"], serde_json::json!(["1-2-3 Ginza"]));
    assert_eq!(profile["tax_registration_number"], "anything");
    assert_eq!(
        profile["contact_lines"],
        serde_json::json!(["03-0000-0000"])
    );
    assert_eq!(profile["footer_lines"], serde_json::json!(["Thank you"]));
    assert!(
        !version.is_empty(),
        "the answer names the version it produced"
    );

    let entries = audit.entries.lock().expect("lock").clone();
    let [entry] = entries.as_slice() else {
        panic!("one audit entry: {entries:?}");
    };
    assert_eq!(entry.action, "config.store_profile.publish");
    assert_eq!(entry.entity_type, "store");
    assert_eq!(entry.entity_id, store_id().as_ulid().to_string());
    assert_eq!(entry.tenant_id, Some(tenant()));
    let mut recorded = profile.clone();
    recorded["config_version_id"] = serde_json::Value::String(version.clone());
    assert_eq!(
        entry.after.as_ref(),
        Some(&recorded),
        "the trail records what was published, and the version it made"
    );
}

/// A store profile is refused before anything is written: a role that may not publish, an id that
/// is not a ULID, and a number that is not the shape the country issues, each naming its field.
#[tokio::test]
async fn a_store_profile_is_refused_before_it_is_written_and_records_nothing() {
    let admin = provisioned_admin();
    let config_trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = store_profile_app_with(
        admin.clone(),
        config_trees.clone(),
        Arc::new(AuditSink::new(audit.clone())),
    );
    // The owner logs in first: the login names no email, so it is the only admin when it does.
    let cookie = admin_cookie(&router).await;
    let body = |store: &str, number: &str| {
        serde_json::json!({
            "tenant_id": tenant().as_ulid().to_string(),
            "store_id": store,
            "legal_name": "Demo Pizza Japan K.K.",
            "tax_registration_number": number,
            "country_code": " JP ",
        })
    };
    let store = store_id().as_ulid().to_string();

    let viewer = role_session_cookie(&admin, AdminRole::Viewer, "viewer-token").await;
    let by_viewer = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/store-profile",
            &body(&store, "T1234567890123"),
            &viewer,
        ))
        .await
        .expect("route the publish");
    assert_eq!(by_viewer.status(), StatusCode::FORBIDDEN);

    for (sent, field, reason) in [
        (body("not-a-ulid", "T1"), "store_id", None),
        (
            body(&store, " T123456789012 "),
            "tax_registration_number",
            Some("INVALID_FORMAT"),
        ),
    ] {
        let refused = router
            .clone()
            .oneshot(put_with_cookie(
                "/admin/config/store-profile",
                &sent,
                &cookie,
            ))
            .await
            .expect("route the publish");
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{sent}");
        let refusal = json_body(refused).await;
        assert_eq!(refusal["error"]["details"][0]["field"], field, "{refusal}");
        if let Some(reason) = reason {
            assert_eq!(
                refusal["error"]["details"][0]["reason"], reason,
                "{refusal}"
            );
        }
    }
    assert!(
        config_trees
            .load(tenant(), store_id())
            .await
            .expect("load")
            .is_none()
    );
    assert!(audit.entries.lock().expect("lock").is_empty());
}

/// The e-invoice symbol routes over a fresh tree and ledger (ADR-0240).
fn symbol_router(trees: &FakeConfigTrees) -> axum::Router {
    let admin = provisioned_admin();
    http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    ))
    .merge(http::einvoice_symbol_router(
        trees.clone(),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
        Arc::new(InMemorySymbolLedger::default()),
    ))
}

fn symbol_body(store: pos_proto::ids::StoreId, symbol: Option<&str>) -> serde_json::Value {
    let mut body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store.as_ulid().to_string(),
    });
    if let Some(symbol) = symbol {
        body["symbol"] = serde_json::json!(symbol);
    }
    body
}

/// ADR-0225 decision 2: HQ gives one store its e-invoice symbol, written on the store's own
/// `einvoice` node beside its settings, and a value that is not a symbol is refused, naming it.
#[tokio::test]
async fn a_store_is_given_its_einvoice_symbol_beside_its_settings() {
    let trees = FakeConfigTrees::default();
    let router = symbol_router(&trees);
    let cookie = admin_cookie(&router).await;
    let publish = |symbol: &str| {
        put_with_cookie(
            "/admin/config/einvoice-symbol",
            &symbol_body(store_id(), Some(symbol)),
            &cookie,
        )
    };

    for symbol in ["1C26MAA", "1C26MAB", "1C26MAA"] {
        let published = router
            .clone()
            .oneshot(publish(symbol))
            .await
            .expect("route the publish");
        assert_eq!(published.status(), StatusCode::OK, "{symbol}");
    }
    let state = trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    assert_eq!(
        state.record.layers[2]["einvoice"]["symbol"], "1C26MAA",
        "the latest symbol replaces the last, on the Store layer, and a store may be given its own \
         symbol again"
    );

    for refused in ["", "a name", "1C26MAA/00000001x"] {
        let response = router
            .clone()
            .oneshot(publish(refused))
            .await
            .expect("route the publish");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{refused:?}");
        let body = json_body(response).await;
        assert_eq!(body["error"]["details"][0]["field"], "symbol");
        assert_eq!(body["error"]["details"][0]["reason"], "INVALID_FORMAT");
    }
}

/// ADR-0240 decisions 2 and 3: a symbol another store of the tenant was given is refused by hand,
/// and allocation gives each Vietnamese store the next symbol no store of the tenant held.
#[tokio::test]
async fn each_vietnamese_store_is_allocated_a_symbol_of_its_own() {
    let trees = FakeConfigTrees::default();
    let other_store = pos_proto::ids::StoreId::new(Ulid::from_u128(0x5707_e002));
    for store in [store_id(), other_store] {
        trees.seed_store_layer(
            tenant(),
            store,
            serde_json::json!({ "locale": { "country_code": "VN", "timezone": "Asia/Ho_Chi_Minh" } }),
        );
    }
    let router = symbol_router(&trees);
    let cookie = admin_cookie(&router).await;

    let by_hand = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/einvoice-symbol",
            &symbol_body(other_store, Some("1C23MAA")),
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(by_hand.status(), StatusCode::OK);

    let taken = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/einvoice-symbol",
            &symbol_body(store_id(), Some("1C23MAA")),
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(taken.status(), StatusCode::CONFLICT);
    let body = json_body(taken).await;
    assert_eq!(
        body["error"]["details"][0]["reason"],
        "E_INVOICE_SYMBOL_IN_USE"
    );

    let allocated = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/config/einvoice-symbol/allocate",
            &symbol_body(store_id(), None),
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(allocated.status(), StatusCode::OK);
    let body = json_body(allocated).await;
    let symbol = body["symbol"].as_str().expect("a symbol").to_owned();
    assert_eq!(
        symbol, "1C23MAB",
        "the test clock's year, and the first index after the hand-typed AA"
    );
    let state = trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    assert_eq!(
        state.record.layers[2]["einvoice"]["symbol"],
        symbol.as_str()
    );

    // ADR-0251 decision 6: a HYBRID store's offline symbol comes from the same ledger, never the
    // symbol it numbers under online, and the symbol stays as it was.
    let mut offline_body = symbol_body(store_id(), None);
    offline_body["offline"] = serde_json::json!(true);
    let offline = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/config/einvoice-symbol/allocate",
            &offline_body,
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(offline.status(), StatusCode::OK);
    let offline = json_body(offline).await["symbol"]
        .as_str()
        .expect("a symbol")
        .to_owned();
    assert_eq!(
        offline, "1C23MAC",
        "the next symbol no store of the tenant holds"
    );
    let state = trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    let node = &state.record.layers[2]["einvoice"];
    assert_eq!(node["symbol"], symbol.as_str());
    assert_eq!(node["offline_symbol"], offline.as_str());
}

/// ADR-0391 decision 2: a store activated on the morning of 1 January is given that year's symbol, on its own
/// calendar and not UTC's, which is still in December.
#[tokio::test]
async fn a_symbol_carries_the_year_it_is_where_the_store_is() {
    use pos_cloud::einvoice::automatic::{Trigger, allocate_if_automatic};
    // 2027-01-01T00:00 in Vietnam.
    let new_year = 1_798_736_400_000_i64;
    for (now_ms, year) in [(new_year - 1, "26"), (new_year, "27")] {
        let trees = FakeConfigTrees::default();
        trees.seed_store_layer(
            tenant(),
            store_id(),
            serde_json::json!({
                "locale": { "country_code": "VN", "timezone": "Asia/Ho_Chi_Minh" },
                "einvoice": { "symbol_allocation": "EINVOICE_SYMBOL_ALLOCATION_AUTOMATIC" },
            }),
        );
        let record = allocate_if_automatic(
            &trees,
            &InMemorySymbolLedger::default(),
            tenant(),
            store_id(),
            None,
            pos_proto::time::Timestamp::from_milliseconds_since_epoch(now_ms).expect("an instant"),
            Trigger::Activation,
        )
        .await
        .expect("a symbol");
        assert_eq!(record.symbol.get(2..4), Some(year), "{}", record.symbol);
    }
}

/// A store with no timezone has no year of its own, so no symbol is guessed for it.
#[tokio::test]
async fn a_store_without_a_timezone_is_not_allocated_a_symbol() {
    let trees = FakeConfigTrees::default();
    trees.seed_store_layer(
        tenant(),
        store_id(),
        serde_json::json!({ "locale": { "country_code": "VN" } }),
    );
    let router = symbol_router(&trees);
    let cookie = admin_cookie(&router).await;
    let refused = router
        .oneshot(post_with_cookie(
            "/admin/config/einvoice-symbol/allocate",
            &symbol_body(store_id(), None),
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body = json_body(refused).await;
    assert_eq!(
        body["error"]["details"][0]["reason"],
        "TIMEZONE_NOT_PUBLISHED"
    );
}

/// ADR-0240 decision 3: a store with no country, or one with no rule, is told to type it by hand.
#[tokio::test]
async fn a_store_whose_country_has_no_rule_is_not_allocated_a_symbol() {
    let trees = FakeConfigTrees::default();
    trees.seed_store_layer(
        tenant(),
        store_id(),
        serde_json::json!({ "locale": { "country_code": "JP", "timezone": "Asia/Tokyo" } }),
    );
    let router = symbol_router(&trees);
    let cookie = admin_cookie(&router).await;
    let refused = router
        .oneshot(post_with_cookie(
            "/admin/config/einvoice-symbol/allocate",
            &symbol_body(store_id(), None),
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body = json_body(refused).await;
    assert_eq!(
        body["error"]["details"][0]["reason"],
        "E_INVOICE_SYMBOL_NO_RULE"
    );
}

/// The `vendors` node has two writers: the vendor policies here (ADR-0080, `{"policies": [...]}`)
/// and the delivery connections the integrations publish writes (ADR-0215, `{"vendors": [...]}`).
/// The read used to answer the node whole, which the console read as policies and threw on, and a
/// policy publish replaced the node, which the edge reads as a store taking no vendor at all.
#[tokio::test]
async fn a_vendor_policy_publish_keeps_the_store_s_delivery_connections() {
    use pos_cloud::config_tree::{CapabilityValidator, ConfigLevel, ConfigTree};
    use pos_cloud::version::Versioned;
    use pos_proto::ids::ConfigVersionId;
    use pos_proto::vendors::PublishedVendors;

    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    // The store as an integrations publish leaves it.
    let connections = serde_json::json!([{
        "vendor_id": "00000000000000000000000001",
        "display_name": "Sandbox delivery",
        "staff_confirm": true,
        "prep_minutes": 20
    }]);
    let mut tree = ConfigTree::new(store_id(), CapabilityValidator);
    tree.publish(
        ConfigLevel::Store,
        serde_json::json!({ "vendors": { "vendors": connections } }),
        ConfigVersionId::new(Ulid::from_u128(1)),
        vec!["vendors".to_owned()],
    )
    .expect("the integrations publish");
    let version = trees.mint();
    trees.rows.lock().expect("lock").insert(
        (tenant(), store_id()),
        Versioned::new(tree.state(), version),
    );

    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    ))
    .merge(http::config_channels_router(
        trees.clone(),
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ));
    let cookie = admin_cookie(&router).await;
    let read_path = format!(
        "/admin/config/vendors?tenant_id={}&store_id={}",
        tenant().as_ulid(),
        store_id().as_ulid()
    );

    // The connections are not policies: the read answers none rather than a shape it does not document.
    let before = router
        .clone()
        .oneshot(get_with_cookie(&read_path, &cookie))
        .await
        .expect("route the read");
    assert_eq!(before.status(), StatusCode::OK);
    assert!(json_body(before).await.is_null());

    let policies = serde_json::json!([{
        "vendor": "Sandbox delivery",
        "enabled": true,
        "availability": "VENDOR_AVAILABILITY_BUSY",
        "prep_minutes": 25,
        "suppressed_items": []
    }]);
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id().as_ulid().to_string(),
        "policies": policies,
    });
    let published = router
        .clone()
        .oneshot(put_with_cookie("/admin/config/vendors", &body, &cookie))
        .await
        .expect("route the publish");
    assert_eq!(published.status(), StatusCode::OK);

    let read = router
        .oneshot(get_with_cookie(&read_path, &cookie))
        .await
        .expect("route the read");
    assert_eq!(
        json_body(read).await,
        serde_json::json!({ "policies": policies })
    );

    // The store still takes the vendor it took: the edge's reading of the node is unchanged.
    let state = trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a tree")
        .record;
    let node = state.effective()["vendors"].clone();
    assert_eq!(node["vendors"], connections);
    let run: PublishedVendors = serde_json::from_value(node).expect("the edge's shape");
    assert_eq!(run.vendors().len(), 1);
    assert!(run.is_valid());
}
