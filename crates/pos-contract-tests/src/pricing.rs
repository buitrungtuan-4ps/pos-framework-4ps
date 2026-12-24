// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The pricing contract: one table of cases the edge's line routes and the cloud's quote must
//! both answer the same way
//! ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4).
//!
//! The table is `fixtures/pricing/cases.json`: a small fake catalog as an operator authors it
//! (items, one menu, placements, a channel price rule, option groups, the store's tax rates) and
//! the cases, each a line (channel, item, quantity, options as a tree) with the unit price, line
//! total and tax rate it is sold at, or the refusal each side gives.
//!
//! The two sides start from different places, and the chain between them is what is tested:
//!
//! 1. The **cloud** test authors the catalog through the console routes, publishes it, and checks
//!    the compiled book against `fixtures/pricing/book.json`, with every generated id replaced by
//!    the fixture's own. It then asks `POST /admin/catalog/quote` (and, for the cases its shape
//!    can carry, `POST /admin/catalog/quote/drafts`) for every case.
//! 2. The **edge** test installs that same `book.json` and the fixture's tax rates, and sends every
//!    case to `POST /api/tables/{id}/lines` (dine-in) and `POST /api/orders/{id}/lines`, reading the
//!    priced line from `sales.order_line.added`.
//!
//! A compiler change shows up as a `book.json` difference on the cloud side; a pricing change on
//! either side shows up as a case one side answers differently from the table.
//!
//! Each side names its refusals in its own vocabulary — the cloud's quote reasons are finer than
//! the edge's `pos-error-reason` tokens — so a refusal case lists both, and the table is also the
//! one place that says which cloud reason maps to which edge token.

#![expect(
    clippy::expect_used,
    reason = "the fixture is compiled in; a fixture that does not parse is a broken test, and a \
              panic naming the file is the clearest way to say so"
)]

use std::collections::BTreeMap;

use pos_proto::enums::SalesChannel;
use pos_proto::ids::{MenuItemId, TaxClassId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::MenuBook;
use pos_proto::ulid::Ulid;
use pos_proto::{Open, WireEnum};
use serde::Deserialize;

/// The case table, as committed.
pub const CASES_JSON: &str = include_str!("../fixtures/pricing/cases.json");

/// The book the cloud compiles from the table's catalog, with the table's ids, as committed.
pub const BOOK_JSON: &str = include_str!("../fixtures/pricing/book.json");

/// Where [`BOOK_JSON`] lives, for the cloud test to rewrite under `POS_UPDATE_SNAPSHOTS`.
pub const BOOK_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/pricing/book.json");

/// The whole table.
#[derive(Debug, Clone, Deserialize)]
pub struct PricingFixture {
    /// The ISO 4217 code every price is in.
    pub currency_code: String,
    /// The store's tax rates.
    pub tax_rates: Vec<TaxRow>,
    /// The one menu the items are placed on.
    pub menu: MenuRow,
    /// Every item, placed or not.
    pub items: Vec<ItemRow>,
    /// The menu's placements.
    pub placements: Vec<PlacementRow>,
    /// The menu's channel price rules.
    pub price_rules: Vec<PriceRuleRow>,
    /// The option groups.
    pub groups: Vec<GroupRow>,
    /// The cases.
    pub cases: Vec<Case>,
}

/// One tax rate: a class on a channel.
#[derive(Debug, Clone, Deserialize)]
pub struct TaxRow {
    /// The class, as the number its id is made from.
    pub tax_class: u128,
    /// A `SALES_CHANNEL_*` token.
    pub sales_channel: String,
    /// The rate, in basis points.
    pub bps: u32,
}

/// The menu.
#[derive(Debug, Clone, Deserialize)]
pub struct MenuRow {
    /// The number its id is made from in [`BOOK_JSON`].
    pub id: u128,
    /// Its name.
    pub name: String,
}

/// One catalog item.
#[derive(Debug, Clone, Deserialize)]
pub struct ItemRow {
    /// The key cases and placements name it by.
    pub key: String,
    /// The number its id is made from in [`BOOK_JSON`] and on the edge.
    pub id: u128,
    /// Its name.
    pub name: String,
    /// Its tax class, as the number the class id is made from.
    pub tax_class: u128,
    /// An open-price item's bounds, minimum and maximum, in minor units.
    #[serde(default)]
    pub open_price: Option<[i64; 2]>,
}

/// One placement on the menu.
#[derive(Debug, Clone, Deserialize)]
pub struct PlacementRow {
    /// The item's key.
    pub item: String,
    /// Typed prices by `SALES_CHANNEL_*` token, in minor units.
    pub prices: BTreeMap<String, i64>,
    /// Whether it is on sale; on sale when absent.
    #[serde(default = "on_sale")]
    pub available: bool,
    /// Prices typed for price lists
    /// ([ADR-0302](../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
    /// decision 1), by `SALES_CHANNEL_*` token and then code, in minor units; none when absent.
    #[serde(default)]
    pub list_prices: BTreeMap<String, BTreeMap<String, i64>>,
}

const fn on_sale() -> bool {
    true
}

/// One channel price rule.
#[derive(Debug, Clone, Deserialize)]
pub struct PriceRuleRow {
    /// The channel it derives.
    pub sales_channel: String,
    /// The price list it prices under the channel
    /// ([ADR-0300](../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md));
    /// the channel's own rule when absent.
    #[serde(default)]
    pub price_list_code: Option<String>,
    /// The channel it derives from.
    pub base_sales_channel: String,
    /// A `PRICE_ADJUST_MODE_*` token.
    pub adjust_mode: String,
    /// The amount added, in minor units, for `PLUS_AMOUNT`.
    #[serde(default)]
    pub amount: Option<i64>,
    /// The share added, in basis points, for `PLUS_PERCENT`.
    #[serde(default)]
    pub bps: Option<i64>,
    /// The step the result is rounded half up to, in minor units; 0 for none.
    #[serde(default)]
    pub rounding_step: i64,
}

/// One option group.
#[derive(Debug, Clone, Deserialize)]
pub struct GroupRow {
    /// The key it is known by.
    pub key: String,
    /// The number its id is made from in [`BOOK_JSON`].
    pub id: u128,
    /// Its name.
    pub name: String,
    /// The fewest choices.
    pub min_select: u16,
    /// The most choices.
    pub max_select: u16,
    /// The keys of the items it is offered on.
    pub assigned_to: Vec<String>,
    /// Its options.
    pub options: Vec<OptionRow>,
}

/// One option of a group.
#[derive(Debug, Clone, Deserialize)]
pub struct OptionRow {
    /// The option's item key.
    pub item: String,
    /// An `OPTION_PRICE_MODE_*` token.
    pub price_mode: String,
    /// The amount, for the modes that take one.
    #[serde(default)]
    pub price_amount: Option<i64>,
    /// The share, for `ITEM_PLUS_PERCENT`.
    #[serde(default)]
    pub price_bps: Option<i64>,
}

/// One case: a line and what it comes to.
#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    /// What the case shows, as a failure names it.
    pub name: String,
    /// A `SALES_CHANNEL_*` token.
    pub sales_channel: String,
    /// The price list a vendor's order names (ADR-0300); the channel's prices when absent.
    #[serde(default)]
    pub price_list_code: Option<String>,
    /// The line's item key.
    pub item: String,
    /// Whole units.
    pub quantity: i64,
    /// The options, as a tree.
    #[serde(default)]
    pub choices: Vec<CaseChoice>,
    /// What it comes to.
    pub expect: Expected,
}

/// One chosen option.
#[derive(Debug, Clone, Deserialize)]
pub struct CaseChoice {
    /// The option's item key.
    pub item: String,
    /// How many, per one of what it is chosen for.
    #[serde(default = "one")]
    pub quantity: u16,
    /// The index of the earlier choice it is chosen under; the line's item when absent.
    #[serde(default)]
    pub parent_index: Option<u16>,
}

const fn one() -> u16 {
    1
}

/// What a case comes to, as written in the table.
#[derive(Debug, Clone, Deserialize)]
pub struct Expected {
    /// The price of one, in minor units.
    #[serde(default)]
    pub unit_price: Option<i64>,
    /// The line's total, in minor units.
    #[serde(default)]
    pub line_total: Option<i64>,
    /// The tax rate, in basis points.
    #[serde(default)]
    pub tax_bps: Option<u32>,
    /// The refusal, in each side's words.
    #[serde(default)]
    pub refusal: Option<Refusal>,
}

/// A refusal in each side's words.
#[derive(Debug, Clone, Deserialize)]
pub struct Refusal {
    /// The quote's `details[0].reason`.
    pub cloud: String,
    /// The edge's `pos-error-reason`.
    pub edge: String,
}

/// Which side answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The cloud's quote.
    Cloud,
    /// The edge's line routes.
    Edge,
}

/// What one side answered for a case, or what the table says it must.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Sold at these figures.
    Priced {
        /// The price of one, in minor units.
        unit_price: i64,
        /// The line's total, in minor units.
        line_total: i64,
        /// The tax rate, in basis points.
        tax_bps: u32,
    },
    /// Refused, with this token.
    Refused(String),
}

impl Case {
    /// What `side` must answer.
    ///
    /// # Panics
    ///
    /// When the case gives neither a refusal nor all three figures.
    #[must_use]
    pub fn expected(&self, side: Side) -> Outcome {
        if let Some(refusal) = &self.expect.refusal {
            return Outcome::Refused(match side {
                Side::Cloud => refusal.cloud.clone(),
                Side::Edge => refusal.edge.clone(),
            });
        }
        Outcome::Priced {
            unit_price: self
                .expect
                .unit_price
                .expect("a priced case gives unit_price"),
            line_total: self
                .expect
                .line_total
                .expect("a priced case gives line_total"),
            tax_bps: self.expect.tax_bps.expect("a priced case gives tax_bps"),
        }
    }

    /// The case's channel.
    ///
    /// # Panics
    ///
    /// When the token is not a channel this build knows.
    #[must_use]
    pub fn channel(&self) -> SalesChannel {
        channel(&self.sales_channel)
    }
}

impl PricingFixture {
    /// The id of the item `key`, as the book and the edge know it.
    ///
    /// # Panics
    ///
    /// When no item has that key.
    #[must_use]
    pub fn item_id(&self, key: &str) -> MenuItemId {
        let item = self
            .items
            .iter()
            .find(|item| item.key == key)
            .expect("every key a case names is an item in the table");
        MenuItemId::new(Ulid::from_u128(item.id))
    }

    /// The store's tax table.
    #[must_use]
    pub fn tax_rate_table(&self) -> TaxRateTable {
        self.tax_rates
            .iter()
            .fold(TaxRateTable::new(), |table, row| {
                table.with(
                    tax_class_id(row.tax_class),
                    channel(&row.sales_channel),
                    TaxRate::from_basis_points(row.bps),
                )
            })
    }
}

/// The table, parsed.
///
/// # Panics
///
/// When `cases.json` does not parse.
#[must_use]
pub fn fixture() -> PricingFixture {
    serde_json::from_str(CASES_JSON).expect("fixtures/pricing/cases.json parses")
}

/// The committed compiled book.
///
/// # Panics
///
/// When `book.json` does not parse as a book.
#[must_use]
pub fn book() -> MenuBook {
    serde_json::from_str(BOOK_JSON).expect("fixtures/pricing/book.json parses as a MenuBook")
}

/// The id a table number stands for, as text: the same id on both sides.
#[must_use]
pub fn ulid_text(n: u128) -> String {
    Ulid::from_u128(n).to_string()
}

/// The tax class a table number stands for.
#[must_use]
pub fn tax_class_id(n: u128) -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(n))
}

/// A rate given as a fraction, in basis points, when it is a whole number of them.
#[must_use]
pub fn bps_of(numerator: i64, denominator: i64) -> Option<u32> {
    let scaled = numerator.checked_mul(10_000)?;
    if denominator == 0 || scaled % denominator != 0 {
        return None;
    }
    u32::try_from(scaled / denominator).ok()
}

/// The channel a `SALES_CHANNEL_*` token names.
///
/// # Panics
///
/// When the token is not a channel this build knows.
#[must_use]
pub fn channel(token: &str) -> SalesChannel {
    serde_json::from_value::<Open<SalesChannel>>(serde_json::Value::String(token.to_owned()))
        .ok()
        .and_then(|open| open.require().ok())
        .filter(|known| *known != <SalesChannel as WireEnum>::UNSPECIFIED)
        .expect("a SALES_CHANNEL_* token this build knows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_parses_and_every_key_it_names_is_an_item() {
        let table = fixture();
        assert!(!table.cases.is_empty());
        for case in &table.cases {
            let _ = table.item_id(&case.item);
            let _ = case.channel();
            for choice in &case.choices {
                let _ = table.item_id(&choice.item);
            }
            assert_eq!(
                case.expected(Side::Cloud) == case.expected(Side::Edge),
                case.expect.refusal.is_none()
                    || case
                        .expect
                        .refusal
                        .as_ref()
                        .is_some_and(|refusal| refusal.cloud == refusal.edge),
                "{}",
                case.name
            );
        }
        for placement in &table.placements {
            let _ = table.item_id(&placement.item);
        }
    }

    #[test]
    fn a_rate_reads_in_basis_points_only_when_whole() {
        assert_eq!(bps_of(1, 10), Some(1_000));
        assert_eq!(bps_of(800, 10_000), Some(800));
        assert_eq!(bps_of(1, 3), None);
        assert_eq!(bps_of(1, 0), None);
    }
}
