// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's half of the pricing contract
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4, `pos_contract_tests::pricing`): the shared table's catalog, authored through the
//! console routes, compiles to the committed book the edge's half prices on, and every case is
//! quoted as the table says. The edge's half is `crates/pos-edge/tests/pricing_contract.rs`.

use std::collections::BTreeMap;

use axum::http::StatusCode;
use pos_cloud::tax::TaxRateEntry;
use pos_contract_tests::pricing::{
    self, BOOK_JSON, BOOK_PATH, Case, Outcome, PricingFixture, Side, bps_of,
};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::TaxRate;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::catalog_publish::{catalog_publish_app_rated, publish_menu_prerequisites};
use crate::{
    FakeCatalog, FakeConfigTrees, FakeTaxRates, admin_cookie, get_with_cookie, json_body,
    post_with_cookie, provisioned_admin, put_with_cookie, ulid_text,
};

/// The table's tax rates, as the tenant's tax table.
fn rated(table: &PricingFixture) -> FakeTaxRates {
    let rates = FakeTaxRates::default();
    let tenant = TenantId::new(Ulid::from_u128(TENANT));
    for row in &table.tax_rates {
        rates.rows.lock().expect("lock").push((
            tenant,
            TaxRateEntry::new(
                pricing::tax_class_id(row.tax_class),
                pricing::channel(&row.sales_channel),
                TaxRate::from_basis_points(row.bps),
            ),
        ));
    }
    rates
}

/// The console session, the routes, and the ids the cloud gave each key.
struct Authored {
    router: axum::Router,
    cookie: String,
    menu_id: String,
    /// Item key -> the id the cloud gave it.
    items: BTreeMap<String, String>,
    /// The cloud's id -> the table's, for every id the book carries.
    table_ids: BTreeMap<String, String>,
}

const TENANT: u128 = 1;
const STORE: u128 = 2;
/// The first edge release that reads option prices (ADR-0291 decision 12).
const OPTION_LINKS_RELEASE: &str = "0.15.0";

async fn created(router: &axum::Router, cookie: &str, path: &str, body: &Value) -> Value {
    let answer = router
        .clone()
        .oneshot(post_with_cookie(path, body, cookie))
        .await
        .expect("route");
    assert_eq!(answer.status(), StatusCode::CREATED, "{path}: {body}");
    json_body(answer).await
}

/// Authors the table's catalog through the console routes.
async fn author(table: &PricingFixture) -> Authored {
    // The store reads option prices (ADR-0291), so the publish gate lets the book through.
    let releases = pos_cloud_config::package_pin::InMemoryReleases::new();
    releases.report(
        TenantId::new(Ulid::from_u128(TENANT)),
        StoreId::new(Ulid::from_u128(STORE)),
        OPTION_LINKS_RELEASE,
    );
    let router = catalog_publish_app_rated(
        provisioned_admin(),
        (FakeCatalog::default(), FakeConfigTrees::default()),
        rated(table),
        releases,
    );
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(TENANT);
    let money = |minor: i64| json!({ "currency_code": table.currency_code, "amount_minor": minor });
    let mut items = BTreeMap::new();
    let mut table_ids = BTreeMap::new();
    for item in &table.items {
        let mut body = json!({
            "tenant_id": tenant, "name": item.name,
            "tax_class_id": pricing::ulid_text(item.tax_class),
        });
        if let Some([minimum, maximum]) = item.open_price {
            body["codes"] =
                json!({ "open_price": { "minimum": money(minimum), "maximum": money(maximum) } });
        }
        let made = created(&router, &cookie, "/admin/catalog/items", &body).await;
        let id = made["menu_item_id"].as_str().expect("an id").to_owned();
        table_ids.insert(id.clone(), pricing::ulid_text(item.id));
        items.insert(item.key.clone(), id);
    }
    let menu = created(
        &router,
        &cookie,
        "/admin/catalog/menus",
        &json!({ "tenant_id": tenant, "name": table.menu.name }),
    )
    .await;
    let menu_id = menu["menu_id"].as_str().expect("a menu id").to_owned();
    table_ids.insert(menu_id.clone(), pricing::ulid_text(table.menu.id));
    let mut authored = Authored {
        router,
        cookie,
        menu_id,
        items,
        table_ids,
    };
    place_and_derive(&authored, table).await;
    author_groups(&mut authored, table).await;
    publish_menu_prerequisites(
        &authored.router,
        &authored.cookie,
        &tenant,
        &ulid_text(STORE),
    )
    .await;
    authored
}

/// The table's placements and channel rules, on the authored menu.
async fn place_and_derive(authored: &Authored, table: &PricingFixture) {
    let Authored {
        router,
        cookie,
        menu_id,
        items,
        ..
    } = authored;
    let tenant = ulid_text(TENANT);
    let money = |minor: i64| json!({ "currency_code": table.currency_code, "amount_minor": minor });
    for placement in &table.placements {
        let prices: Vec<Value> = placement
            .prices
            .iter()
            .map(
                |(channel, minor)| json!({ "sales_channel": channel, "unit_price": money(*minor) }),
            )
            .collect();
        let list_prices: Vec<Value> = placement
            .list_prices
            .iter()
            .flat_map(|(channel, lists)| {
                lists.iter().map(move |(code, minor)| {
                    json!({
                        "sales_channel": channel, "price_list_code": code,
                        "unit_price": money(*minor),
                    })
                })
            })
            .collect();
        created(
            router,
            cookie,
            &format!("/admin/catalog/menus/{menu_id}/placements"),
            &json!({
                "menu_id": menu_id, "menu_item_id": items[&placement.item], "tenant_id": tenant,
                "available": placement.available, "prices": prices, "list_prices": list_prices,
            }),
        )
        .await;
    }
    for rule in &table.price_rules {
        let set = router
            .clone()
            .oneshot(put_with_cookie(
                &format!(
                    "/admin/catalog/menus/{menu_id}/price-rules/{}",
                    rule.sales_channel
                ),
                &{
                    let mut body = json!({
                        "tenant_id": tenant, "base_sales_channel": rule.base_sales_channel,
                        "adjust_mode": rule.adjust_mode, "rounding_step": rule.rounding_step,
                    });
                    if let Some(amount) = rule.amount {
                        body["amount"] = json!(amount);
                    }
                    if let Some(bps) = rule.bps {
                        body["bps"] = json!(bps);
                    }
                    if let Some(code) = &rule.price_list_code {
                        body["price_list_code"] = json!(code);
                    }
                    body
                },
                cookie,
            ))
            .await
            .expect("route the rule");
        assert_eq!(set.status(), StatusCode::OK, "{}", rule.sales_channel);
    }
}

/// The table's option groups, each id the cloud gives one noted against the table's.
async fn author_groups(authored: &mut Authored, table: &PricingFixture) {
    let tenant = ulid_text(TENANT);
    for group in &table.groups {
        let options: Vec<Value> = group
            .options
            .iter()
            .enumerate()
            .map(|(sort, option)| {
                let mut body = json!({
                    "menu_item_id": authored.items[&option.item], "price_mode": option.price_mode,
                    "sort": sort,
                });
                if let Some(amount) = option.price_amount {
                    body["price_amount"] = json!(amount);
                }
                if let Some(bps) = option.price_bps {
                    body["price_bps"] = json!(bps);
                }
                body
            })
            .collect();
        let assignments: Vec<Value> = group
            .assigned_to
            .iter()
            .map(|key| json!({ "menu_item_id": authored.items[key] }))
            .collect();
        let made = created(
            &authored.router,
            &authored.cookie,
            "/admin/catalog/modifier-groups",
            &json!({
                "tenant_id": tenant, "name": group.name, "min_select": group.min_select,
                "max_select": group.max_select, "options": options, "assignments": assignments,
            }),
        )
        .await;
        let id = made["modifier_group_id"]
            .as_str()
            .expect("a group id")
            .to_owned();
        authored.table_ids.insert(id, pricing::ulid_text(group.id));
    }
}

/// The book the store was published, with every cloud id replaced by the table's.
async fn published_book(authored: &Authored) -> Value {
    let (tenant, store) = (ulid_text(TENANT), ulid_text(STORE));
    let published = authored
        .router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/publish",
            &json!({ "tenant_id": tenant, "store_id": store, "menu_id": authored.menu_id }),
            &authored.cookie,
        ))
        .await
        .expect("route the publish");
    assert_eq!(published.status(), StatusCode::OK);
    let effective = authored
        .router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/stores/{store}/config?tenant_id={tenant}"),
            &authored.cookie,
        ))
        .await
        .expect("route the config read");
    assert_eq!(effective.status(), StatusCode::OK);
    let mut text = json_body(effective).await["menu"].to_string();
    for (cloud, table) in &authored.table_ids {
        text = text.replace(cloud.as_str(), table);
    }
    let mut book = serde_json::from_str(&text).expect("the book is JSON");
    in_table_order(&mut book);
    book
}

/// `book` with the lists the compiler orders by id sorted again by the table's ids: the cloud's ids
/// are fresh on every run, and the order they put entries in carries no price.
fn in_table_order(book: &mut Value) {
    match book {
        Value::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                in_table_order(value);
                if let ("items" | "modifier_groups" | "modifier_group_ids", Value::Array(list)) =
                    (key.as_str(), value)
                {
                    list.sort_by_key(Value::to_string);
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(in_table_order),
        _ => {}
    }
}

/// A quote's answer, read as an outcome.
fn outcome_of(status: StatusCode, body: &Value) -> Outcome {
    if status == StatusCode::OK {
        let minor = |field: &str| body[field]["amount_minor"].as_i64().unwrap_or(i64::MIN);
        let tax_bps = bps_of(
            body["tax_rate"]["numerator"].as_i64().unwrap_or(0),
            body["tax_rate"]["denominator"].as_i64().unwrap_or(0),
        )
        .unwrap_or(u32::MAX);
        return Outcome::Priced {
            unit_price: minor("unit_price"),
            line_total: minor("line_total"),
            tax_bps,
        };
    }
    Outcome::Refused(
        body["error"]["details"][0]["reason"]
            .as_str()
            .map_or_else(|| format!("HTTP {status}"), str::to_owned),
    )
}

/// A drafts row's line, read as an outcome.
fn draft_outcome_of(line: &Value) -> Outcome {
    if let Some(reason) = line["refusal_reason"].as_str() {
        return Outcome::Refused(reason.to_owned());
    }
    outcome_of(StatusCode::OK, line)
}

async fn quote(authored: &Authored, case: &Case) -> Outcome {
    let choices: Vec<Value> = case
        .choices
        .iter()
        .map(|choice| {
            let mut body = json!({
                "menu_item_id": authored.items[&choice.item], "quantity": choice.quantity,
            });
            if let Some(parent) = choice.parent_index {
                body["parent_index"] = json!(parent);
            }
            body
        })
        .collect();
    let mut body = json!({
        "tenant_id": ulid_text(TENANT), "store_id": ulid_text(STORE),
        "menu_id": authored.menu_id, "sales_channel": case.sales_channel,
        "menu_item_id": authored.items[&case.item], "quantity": case.quantity,
        "modifier_choices": choices,
    });
    if let Some(code) = &case.price_list_code {
        body["price_list_code"] = json!(code);
    }
    let answer = authored
        .router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/quote",
            &body,
            &authored.cookie,
        ))
        .await
        .expect("route the quote");
    let status = answer.status();
    outcome_of(status, &json_body(answer).await)
}

/// The drafts preview's answer for a case its shape can carry — one of an item, with no option —
/// or `None`. (Without a draft group the preview lists no options to compare.)
async fn quote_draft(authored: &Authored, case: &Case) -> Option<Outcome> {
    if case.quantity != 1 || !case.choices.is_empty() {
        return None;
    }
    let mut body = json!({
        "tenant_id": ulid_text(TENANT), "store_id": ulid_text(STORE),
        "menu_id": authored.menu_id, "sales_channel": case.sales_channel,
        "menu_item_ids": [authored.items[&case.item]],
    });
    if let Some(code) = &case.price_list_code {
        body["price_list_code"] = json!(code);
    }
    let answer = authored
        .router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/quote/drafts",
            &body,
            &authored.cookie,
        ))
        .await
        .expect("route the drafts preview");
    assert_eq!(answer.status(), StatusCode::OK, "{}", case.name);
    Some(draft_outcome_of(
        &json_body(answer).await["items"][0]["line"],
    ))
}

#[tokio::test]
async fn the_shared_catalog_compiles_to_the_book_the_edge_prices_on() {
    let table = pricing::fixture();
    let authored = author(&table).await;
    let book = published_book(&authored).await;
    if std::env::var("POS_UPDATE_SNAPSHOTS").is_ok() {
        let pretty = serde_json::to_string_pretty(&book).expect("pretty JSON");
        std::fs::write(BOOK_PATH, format!("{pretty}\n")).expect("write book.json");
        return;
    }
    let committed: Value = serde_json::from_str(BOOK_JSON).expect("book.json is JSON");
    assert_eq!(
        book, committed,
        "the cloud compiles the shared catalog differently from fixtures/pricing/book.json, which \
         the edge's half prices on; if the change is meant, regenerate it with \
         POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-cloud --test cloud pricing_contract and rerun \
         the edge's half"
    );
}

#[tokio::test]
async fn every_shared_case_is_quoted_as_the_table_says() {
    let table = pricing::fixture();
    let authored = author(&table).await;
    let mut wrong = Vec::new();
    let mut drafted = 0_usize;
    for case in &table.cases {
        let expected = case.expected(Side::Cloud);
        let quoted = quote(&authored, case).await;
        if quoted != expected {
            wrong.push(format!(
                "quote, {}: got {quoted:?}, want {expected:?}",
                case.name
            ));
        }
        if let Some(previewed) = quote_draft(&authored, case).await {
            drafted += 1;
            if previewed != expected {
                wrong.push(format!(
                    "quote/drafts, {}: got {previewed:?}, want {expected:?}",
                    case.name
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        drafted > 0,
        "the drafts preview carries the bare-item cases"
    );
}
