// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One store server carries every country, and the country published for its store says which one acts
//! ([ADR-0390](../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)).

use std::sync::Arc;

use pos_core::decision::Actor;
use pos_edge::app::country::CountryStanding;
use pos_edge::config_client::session_from_config;
use pos_edge::countries::is_valid_tax_code;
use pos_edge::{AppError, Edge, EdgeSession, InMemoryReceipts, LineDraft, StoreIdentity};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_proto::SalesChannel;
use pos_proto::ids::{DeviceId, EmployeeId, MenuItemId, StoreId, TableId, TaxClassId};
use pos_proto::locale::{CountryCode, TaxRate, TaxRateTable, TaxRoundingScope};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

fn actor() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn other_class() -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(77))
}

/// `base` with the country a publish names; `None` publishes a document that names none.
fn published(base: &EdgeSession, country: Option<&str>) -> EdgeSession {
    let document = country.map_or_else(
        || serde_json::json!({ "menu": {} }),
        |code| serde_json::json!({ "locale": { "country_code": code } }),
    );
    session_from_config(base, &document)
}

/// A store selling two dishes of different classes, both at 10 %.
fn store_in(country: Option<&str>) -> Edge<FakeStore> {
    let ten = TaxRate::from_percent(10);
    let rates = TaxRateTable::new()
        .with(EdgeSession::standard_tax_class(), SalesChannel::DineIn, ten)
        .with(
            other_class(),
            SalesChannel::DineIn,
            TaxRate::from_percent(10),
        );
    let session = published(&EdgeSession::before_setup(), country).with_tax_rates(rates);
    Edge::new(
        FakeStore::default(),
        StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seeds")
}

/// Sells one dish of 50,005 in each class at `table`, and answers its bill's tax and total.
async fn bill(edge: &Edge<FakeStore>, table: u128) -> Result<(i64, i64), AppError> {
    let table = TableId::new(Ulid::from_u128(40 + table));
    let price = Money::new(CurrencyCode::VND, 50_005);
    edge.seat_table(actor(), table, None).await?;
    for tax_class_id in [EdgeSession::standard_tax_class(), other_class()] {
        let line = LineDraft {
            menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
            display_name: DisplayName::new("Fake dish"),
            quantity: Quantity::ONE,
            unit_price: price,
            line_total: price,
            tax_class_id,
            tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
            seat: None,
            course_id: None,
            modifier_menu_item_ids: Vec::new(),
        };
        edge.add_line(actor(), table, line).await?;
    }
    let bill = edge.open_bill(actor(), table).await?;
    let totals = edge.bill_totals(bill.bill_id).expect("totals");
    Ok((totals.tax_total.amount_minor, totals.total_due.amount_minor))
}

#[test]
fn a_shipped_build_carries_vietnam_japan_and_india() {
    // The release builds `-p pos-edge` with no feature named, so what its default holds is what every
    // store runs.
    let codes = pos_edge::countries::registry().country_codes();
    for country in [CountryCode::VN, CountryCode::JP, CountryCode::IN] {
        assert!(
            codes.contains(&country),
            "{country} is missing from {codes:?}"
        );
    }
}

#[test]
fn a_tax_code_is_judged_by_the_stores_own_country() {
    let vietnamese = "0100000000";
    let japanese = "T1234567890123";
    let judge = |country: Option<&str>, code: &str| {
        let session = published(&EdgeSession::before_setup(), country);
        is_valid_tax_code(session.country, code)
    };
    assert!(judge(Some("VN"), vietnamese));
    assert!(!judge(Some("VN"), japanese), "Vietnam's check acts");
    assert!(
        !judge(Some("JP"), vietnamese),
        "and Japan's own, not Vietnam's, acts in Japan"
    );
    // Neither country's check where the store has no country, or one this build does not carry.
    assert!(judge(None, "anything"));
    assert!(judge(Some("FR"), "anything"));
}

#[test]
fn tax_rounds_as_the_stores_country_rounds_it_and_a_publish_moves_it() {
    run_ready(async {
        // 5,000.5 of tax on each class: rounded apart in Vietnam, together in Japan (ADR-0226).
        let edge = store_in(Some("VN"));
        assert_eq!(bill(&edge, 1).await.expect("a bill"), (10_002, 110_012));

        let japan = published(&edge.session(), Some("JP"));
        assert_eq!(japan.tax_rounding_scope, TaxRoundingScope::PerRate);
        edge.apply_session(japan);
        assert_eq!(bill(&edge, 2).await.expect("a bill"), (10_001, 110_011));
        assert!(
            !edge.manual_weight_allowed(),
            "Japan's law on weights came too"
        );

        edge.apply_session(published(&edge.session(), Some("VN")));
        assert_eq!(bill(&edge, 3).await.expect("a bill"), (10_002, 110_012));
    });
}

#[test]
fn no_vietnamese_figure_moves_now_that_the_country_acts() {
    run_ready(async {
        // `FR` is a store whose country the build does not carry: what every released store was.
        let before = bill(&store_in(Some("FR")), 1).await.expect("a bill");
        let after = bill(&store_in(Some("VN")), 1).await.expect("a bill");
        assert_eq!((before, after), ((10_002, 110_012), (10_002, 110_012)));
    });
}

#[test]
fn a_store_with_no_country_opens_no_bill_and_one_the_build_lacks_sells() {
    run_ready(async {
        let none = store_in(None);
        assert_eq!(none.session().country_standing(), CountryStanding::None);
        let refused = bill(&none, 1).await;
        assert!(
            matches!(refused, Err(AppError::CountryNotPublished)),
            "{refused:?}"
        );

        let lacking = store_in(Some("FR"));
        assert_eq!(
            lacking.session().country_standing(),
            CountryStanding::NotCarried
        );
        bill(&lacking, 1).await.expect("it sells");
    });
}

#[test]
fn a_document_that_names_no_country_leaves_the_stores_as_it_is() {
    let vietnam = published(&EdgeSession::before_setup(), Some("VN"));
    assert_eq!(published(&vietnam, None).country, vietnam.country);
}
