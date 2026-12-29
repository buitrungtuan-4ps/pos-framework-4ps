// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /v1/qr/menu`: what a guest at a table may order
//! ([ADR-0224](../../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 1).
//!
//! The signed table token is the credential, as it is for the intake beside it, and the same
//! guardrails apply: QR ordering's switch, the store being online, its business hours, and a
//! per-table rate limit. The limit counts reads on a counter of their own, against the store's
//! `qr.guest_reads_per_window` in its rate window
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
//! decision 5), so a guest reading the menu never spends the table's order budget, and a page that
//! re-reads every `qr.menu_refresh_secs` does not run out of reads.
//!
//! The answer is the store's published menu for the QR channel and nothing more: each item's
//! name in the guest's language, its price, whether it can be sold now (which includes what the
//! store's till has sold out, [`crate::sold_out`]), whether it is sold on its
//! own, and the modifier groups it asks about with the rules and option prices as they stand on that
//! item (ADR-0291), so the page asks what the store will check and estimates what it will charge.
//! Tax classes, codes and courses are the store's business and stay off the guest's wire.
//! The request carries no personal data, and none is read or answered.

use std::collections::BTreeSet;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::{Deserialize, Serialize};

use pos_core::business_date::{StoreTimeZone, schedule_time};
use pos_core::menu::sold_at;
use pos_ports::order_in::OrderIn;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{DisplayCategoryId, MenuItemId, ModifierGroupId};
use pos_proto::menu::{GroupPricingMode, ItemKind, MenuEntry, MenuModifierGroup};
use pos_proto::qr::{PublishedQr, SoldOutDisplay};
use pos_proto::text::DisplayName;
use pos_proto::wire_enum::Open;
use pos_proto::{MenuBook, MenuCatalog, Money, SalesChannel, Timestamp};

use super::cache::{Built, MenuKey};
use super::{
    MAX_GUEST_LINE_QUANTITY, MAX_GUEST_LINES, QrState, admit_read, table_token, varies_on_token,
};
use crate::config_tree::ConfigTreeStore;
use crate::http::service_unavailable;
use crate::published_nodes::document;

mod categories;
pub(super) mod document;
mod money;

use categories::{GuestCategory, categories_of};

/// The longest language tag a guest may ask for: BCP 47's own ceiling for a well-formed tag.
const MAX_LANGUAGE_LEN: usize = 35;

/// The guest's query: the language they read, and the table token where an older page still sends
/// it here rather than in the `pos-table-token` header (ADR-0324 decision 5).
#[derive(Debug, Deserialize)]
pub(super) struct MenuQuery {
    /// The HMAC-signed table token. Deprecated: the header carries it, and is read first.
    #[serde(default)]
    table_token: Option<String>,
    /// A BCP 47 language tag. Absent or malformed, the store's display language answers.
    #[serde(default)]
    lang: Option<String>,
}

/// The menu a guest reads.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct GuestMenu {
    /// The language the names are in: the one asked for, else the store's, else `en`.
    pub(super) language: String,
    /// The languages the menu carries names in, sorted, for the page's language switch.
    languages: Vec<String>,
    /// The items, in the menu's order.
    items: Vec<GuestItem>,
    /// The QR channel's top-level display categories, in display order, each holding at least one
    /// dish the guest can order on its own; empty where the store lays out none
    /// (ADR-0328 decision 1).
    categories: Vec<GuestCategory>,
    /// The modifier groups any item asks about.
    modifier_groups: Vec<GuestModifierGroup>,
    /// How often the page re-reads the menu, in seconds: the store's `qr.menu_refresh_secs`. `0`
    /// re-reads only when the page is shown again or a send is refused (ADR-0316 decision 4).
    refresh_secs: u32,
    /// The bounds the intake holds a guest order to, so the page restates none of them
    /// (ADR-0324 decision 3).
    limits: GuestLimits,
    /// How the store writes a number: the `locale` node's `number_format` as published
    /// (ADR-0136), passed through whole, so a field the node gains reaches the page unchanged.
    /// Absent where the store publishes none.
    #[serde(skip_serializing_if = "Option::is_none")]
    number_format: Option<serde_json::Value>,
    /// How many decimals the store's currency has, as the `locale` node publishes it (ADR-0134).
    /// Absent where the store publishes none.
    #[serde(skip_serializing_if = "Option::is_none")]
    currency_exponent: Option<u8>,
}

/// The input bounds of a guest order: the intake's own constants, not store preferences.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct GuestLimits {
    /// The most lines one order may carry.
    max_lines: usize,
    /// The most of one item one line may carry.
    max_line_quantity: i64,
}

/// One item as the guest sees it.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct GuestItem {
    menu_item_id: MenuItemId,
    name: DisplayName,
    /// Integer money in the currency's minor unit, as every price is.
    unit_price: Money,
    /// Whether it can be ordered right now: not 86'd in the published menu, and inside one of the
    /// weekly windows it is sold in, on the store's clock (ADR-0292 decision 3).
    available: bool,
    /// Whether it may be ordered as a line of its own. `false` for an item the menu carries only as
    /// an option, such as a combo's dish (ADR-0291 decision 10); the page lists it under the item
    /// that offers it and never on its own.
    standalone: bool,
    /// Whether it is a combo, whose groups are its slots (ADR-0291 decision 6).
    combo: bool,
    modifier_group_ids: Vec<ModifierGroupId>,
    /// The first of [`GuestMenu`]'s categories that lays the item out; absent where none does, or
    /// where the item is not ordered on its own (ADR-0328 decision 2).
    #[serde(skip_serializing_if = "Option::is_none")]
    display_category_id: Option<DisplayCategoryId>,
    /// Each group this item asks about, in [`modifier_group_ids`](Self::modifier_group_ids)'s order,
    /// with the counts and option prices as they stand on this item.
    modifier_rules: Vec<GuestModifierRule>,
}

/// One group as it stands on one item (ADR-0291 decisions 4, 7 and 10): the item's own counts, and
/// each option at the price it adds on this item, so a combo's dish reads as the set prices it and
/// not at its own price.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct GuestModifierRule {
    modifier_group_id: ModifierGroupId,
    min_select: u16,
    max_select: u16,
    /// How the chosen options' prices add up. `SUM` for a group authored before options, whose
    /// members add their own prices.
    pricing_mode: Open<GroupPricingMode>,
    options: Vec<GuestOption>,
}

/// One option of a group on one item.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct GuestOption {
    menu_item_id: MenuItemId,
    /// What one of it adds, before the group's pricing mode.
    price: Money,
    /// Chosen before the guest taps.
    preselected: bool,
    /// How many of it one line may take.
    max_quantity: u16,
    /// Whether it can be chosen now: not 86'd in the published menu and not sold out at the till
    /// (ADR-0316 decision 2).
    available: bool,
}

/// One modifier group as the guest sees it.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct GuestModifierGroup {
    modifier_group_id: ModifierGroupId,
    name: DisplayName,
    min_select: u16,
    max_select: u16,
    member_menu_item_ids: Vec<MenuItemId>,
}

/// `GET /v1/qr/menu?lang=…` with the table token in the `pos-table-token` header (or, deprecated,
/// in the query), answered `304` when the guest's page already holds the same menu (ADR-0316
/// decision 3).
pub(super) async fn read_qr_menu<X, T, C>(
    State(state): State<QrState<X, T, C>>,
    headers: HeaderMap,
    Query(query): Query<MenuQuery>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let token = table_token(&headers, query.table_token.as_deref());
    let admitted = match admit_read(&state, token).await {
        Ok(admitted) => admitted,
        Err(refused) => return varies_on_token(refused),
    };
    let table = admitted.table;
    if headers
        .get(super::GUEST_ADDRESS_HEADER)
        .is_some_and(|value| value == "table")
    {
        state.services.old_addresses.record(
            table.tenant_id,
            table.store_id,
            table.table_id,
            state.clock.now(),
        );
    }
    // A set that cannot be read leaves the menu as published: the till still refuses a sold-out
    // line on send, so a guest is never sold what the kitchen cannot make.
    let sold_out = state
        .services
        .sold_out
        .sold_out(table.tenant_id, table.store_id)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(store = %table.store_id, %error, "the till's sold-out set could not be read");
            BTreeSet::new()
        });
    let now = state.clock.now();
    let language = query.lang.filter(|tag| well_formed(tag));
    let key = |version| MenuKey {
        tenant: table.tenant_id,
        store: table.store_id,
        version,
        language: language.clone(),
        sold_out: sold_out.iter().copied().collect(),
        minute: now.as_milliseconds_since_epoch().div_euclid(60_000),
    };
    let built = if let Some(built) = state.menu_cache.get(&key(admitted.published.version)) {
        built
    } else {
        // The whole document is read only to build a menu, which is held under the version it is: a publish
        // that landed meanwhile is a newer one.
        let read = document(&state.config_trees, table.tenant_id, table.store_id).await;
        let Some((version, document)) = read else {
            return varies_on_token(service_unavailable("menu"));
        };
        state.menu_cache.get_or_build(key(version), || {
            let menu = guest_menu(&document, language.as_deref(), now, &sold_out);
            // A menu always serialises; an empty body would read as no menu rather than a wrong one.
            Built::new(serde_json::to_vec(&menu).unwrap_or_default())
        })
    };
    varies_on_token(built.respond(&headers, "application/json"))
}

/// The `qr` node of a store's effective document, read field by field as the guardrails are; an
/// absent document or node reads as every default.
pub(super) fn qr_node(effective: Option<&serde_json::Value>) -> PublishedQr {
    effective
        .and_then(|document| document.get(PublishedQr::NODE))
        .and_then(PublishedQr::guardrails)
        .unwrap_or_default()
}

/// The guest's menu from a store's effective document at `now`, with the items in `sold_out`
/// marked as the store's till has them. A `menu` node that does not parse reads as an empty book,
/// which offers nothing rather than guessing a price.
pub(crate) fn guest_menu(
    effective: &serde_json::Value,
    asked: Option<&str>,
    now: Timestamp,
    sold_out: &BTreeSet<MenuItemId>,
) -> GuestMenu {
    let book: MenuBook = effective
        .get("menu")
        .and_then(|node| serde_json::from_value(node.clone()).ok())
        .unwrap_or_default();
    let catalog = book.catalog_for(SalesChannel::Qr);
    let locale = effective.get("locale");
    let store_language = locale
        .and_then(|locale| locale.get("display_language"))
        .and_then(serde_json::Value::as_str)
        .filter(|tag| well_formed(tag));
    let language = asked
        .filter(|tag| well_formed(tag))
        .or(store_language)
        .unwrap_or("en")
        .to_owned();
    let languages = languages_of(catalog, store_language);
    let localized = catalog.localized(&language);
    // The store's own clock, as the edge reads it to refuse a line outside its windows. A store
    // whose zone does not parse is taken as always selling, which the edge still checks.
    let local_now = locale
        .and_then(|locale| locale.get("timezone"))
        .and_then(serde_json::Value::as_str)
        .and_then(|name| StoreTimeZone::from_iana_name(name).ok())
        .and_then(|zone| schedule_time(now, &zone).ok());
    let qr = qr_node(Some(effective));
    let shown = Shown {
        sold_out,
        hide: qr.sold_out_display() == SoldOutDisplay::Hide,
    };
    // An item sold by weight or at a price the cashier types is never offered to a guest, as
    // the kiosk offers neither: nobody at the table weighs it or prices it, and the store would
    // refuse the order (ADR-0223, ADR-0222). Found in the phase-10 demo.
    let mut items: Vec<GuestItem> = localized
        .items()
        .iter()
        .filter(|entry| !entry.codes.sold_by_weight() && entry.codes.open_price.is_none())
        .map(|entry| GuestItem {
            menu_item_id: entry.menu_item_id,
            name: entry.display_name.clone(),
            unit_price: entry.unit_price,
            available: entry.available
                && !sold_out.contains(&entry.menu_item_id)
                && local_now.is_none_or(|at| sold_at(entry, at)),
            standalone: entry.standalone,
            combo: entry.kind.known() == ItemKind::Combo,
            modifier_group_ids: entry.modifier_group_ids.clone(),
            display_category_id: None,
            modifier_rules: rules_on(&localized, entry, &shown),
        })
        // `SOLD_OUT_DISPLAY_HIDE` leaves a dish the store cannot sell now off the menu.
        .filter(|item| item.available || !shown.hide)
        .collect();
    let standalone: BTreeSet<MenuItemId> = items
        .iter()
        .filter(|item| item.standalone)
        .map(|item| item.menu_item_id)
        .collect();
    let (categories, placed) = categories_of(effective, &standalone);
    for item in &mut items {
        item.display_category_id = placed.get(&item.menu_item_id).copied();
    }
    GuestMenu {
        language,
        languages,
        items,
        categories,
        modifier_groups: localized
            .modifier_groups()
            .iter()
            .map(|group| GuestModifierGroup {
                modifier_group_id: group.modifier_group_id,
                name: group.display_name.clone(),
                min_select: group.min_select,
                max_select: group.max_select,
                member_menu_item_ids: group.member_menu_item_ids.clone(),
            })
            .collect(),
        refresh_secs: qr.menu_refresh_secs(),
        limits: GuestLimits {
            max_lines: MAX_GUEST_LINES,
            max_line_quantity: MAX_GUEST_LINE_QUANTITY,
        },
        number_format: locale
            .and_then(|locale| locale.get("number_format"))
            .filter(|format| format.is_object())
            .cloned(),
        currency_exponent: locale
            .and_then(|locale| locale.get("currency_exponent"))
            .and_then(serde_json::Value::as_u64)
            .and_then(|exponent| u8::try_from(exponent).ok()),
    }
}

/// What the guest is shown of a dish the store cannot sell now (ADR-0316 decision 2).
struct Shown<'a> {
    /// What the store's till has sold out.
    sold_out: &'a BTreeSet<MenuItemId>,
    /// Whether such a dish is left off (`SOLD_OUT_DISPLAY_HIDE`) rather than greyed.
    hide: bool,
}

impl Shown<'_> {
    /// Whether the option `id` can be chosen now: its item is not 86'd in the published menu, nor
    /// sold out at the till.
    fn option_available(&self, catalog: &MenuCatalog, id: MenuItemId) -> bool {
        !self.sold_out.contains(&id) && catalog.get(id).is_none_or(|member| member.available)
    }
}

/// The groups `entry` asks about, each with `entry`'s own counts and option prices, resolved as the
/// store prices a line (`pos_core::menu`): an item's override, else the group's option, else, for a
/// group authored before options, the member's own price. An option that cannot be chosen now is
/// marked, or left off where the store hides such dishes.
fn rules_on(catalog: &MenuCatalog, entry: &MenuEntry, shown: &Shown<'_>) -> Vec<GuestModifierRule> {
    catalog
        .groups_for(entry.menu_item_id)
        .into_iter()
        .map(|group| {
            let own = entry
                .modifier_assignments
                .iter()
                .find(|assignment| assignment.modifier_group_id == group.modifier_group_id);
            let overrides = own.map_or(&[][..], |own| own.option_overrides.as_slice());
            let mut every_option_priced = true;
            let options = group
                .member_menu_item_ids
                .iter()
                .filter_map(|id| {
                    let option = overrides
                        .iter()
                        .chain(group.options.iter())
                        .find(|option| option.menu_item_id == *id);
                    if let Some(option) = option {
                        return Some(GuestOption {
                            menu_item_id: *id,
                            price: option.price,
                            preselected: option.preselected,
                            max_quantity: option.max_quantity,
                            available: shown.option_available(catalog, *id),
                        });
                    }
                    every_option_priced = false;
                    catalog.get(*id).map(|member| GuestOption {
                        menu_item_id: *id,
                        price: member.unit_price,
                        preselected: false,
                        max_quantity: 1,
                        available: shown.option_available(catalog, *id),
                    })
                })
                .filter(|option| option.available || !shown.hide)
                .collect();
            GuestModifierRule {
                modifier_group_id: group.modifier_group_id,
                min_select: own.map_or(group.min_select, |own| own.min_select),
                max_select: own.map_or(group.max_select, |own| own.max_select),
                pricing_mode: Open::from_known(if every_option_priced {
                    pricing_mode(group)
                } else {
                    GroupPricingMode::Sum
                }),
                options,
            }
        })
        .collect()
}

/// A group's pricing mode, with an absent or unrecognised one read as `SUM`, as the store reads it.
fn pricing_mode(group: &MenuModifierGroup) -> GroupPricingMode {
    match group.pricing_mode.known() {
        GroupPricingMode::Unspecified => GroupPricingMode::Sum,
        mode => mode,
    }
}

/// Every language an item name is translated into, with the store's own and `en` (each item's
/// untranslated name is the fallback any of them reads).
fn languages_of(catalog: &MenuCatalog, store_language: Option<&str>) -> Vec<String> {
    let mut languages: BTreeSet<String> = catalog
        .items()
        .iter()
        .flat_map(|entry| entry.display_name_translations.keys())
        .filter(|tag| well_formed(tag))
        .cloned()
        .collect();
    languages.insert("en".to_owned());
    if let Some(tag) = store_language {
        languages.insert(tag.to_owned());
    }
    languages.into_iter().collect()
}

/// Whether `tag` has a language tag's shape: 1 to 35 ASCII letters, digits and hyphens. Anything
/// else a guest sends is ignored rather than echoed.
pub(super) fn well_formed(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_LANGUAGE_LEN
        && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{guest_menu, well_formed};
    use pos_proto::Timestamp;
    use pos_proto::ids::MenuItemId;
    use serde_json::json;

    /// Nothing sold out at the till.
    fn none() -> BTreeSet<MenuItemId> {
        BTreeSet::new()
    }

    /// 2026-11-18 (a Wednesday) 12:00 in Ho Chi Minh City, 05:00 UTC.
    fn noon() -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(1_794_978_000_000).expect("a valid instant")
    }

    fn document() -> serde_json::Value {
        json!({
            "locale": { "display_language": "vi" },
            "menu": {
                "channels": [{
                    "sales_channel": "SALES_CHANNEL_QR",
                    "catalog": {
                        "items": [{
                            "menu_item_id": "01HZ0000000000000000000001",
                            "display_name": "Margherita",
                            "display_name_translations": { "vi": "Bánh Margherita", "ja": "マルゲリータ" },
                            "unit_price": { "currency_code": "VND", "amount_minor": 189_000 },
                            "tax_class_id": "01HZ00000000000000000000T1",
                            "modifier_group_ids": ["01HZ00000000000000000000G1"],
                            "codes": { "plu": "101" }
                        }, {
                            "menu_item_id": "01HZ0000000000000000000002",
                            "display_name": "Extra cheese",
                            "unit_price": { "currency_code": "VND", "amount_minor": 20_000 },
                            "tax_class_id": "01HZ00000000000000000000T1",
                            "available": false
                        }],
                        "modifier_groups": [{
                            "modifier_group_id": "01HZ00000000000000000000G1",
                            "display_name": "Toppings",
                            "display_name_translations": { "vi": "Thêm" },
                            "min_select": 0,
                            "max_select": 2,
                            "member_menu_item_ids": ["01HZ0000000000000000000002"]
                        }]
                    }
                }]
            }
        })
    }

    #[test]
    fn the_guest_reads_names_in_their_language_and_nothing_the_store_keeps() {
        let menu = serde_json::to_value(guest_menu(&document(), Some("ja"), noon(), &none()))
            .expect("encode");
        assert_eq!(menu["language"], "ja");
        assert_eq!(menu["languages"], json!(["en", "ja", "vi"]));
        assert_eq!(menu["items"][0]["name"], "マルゲリータ");
        assert_eq!(menu["items"][0]["unit_price"]["amount_minor"], 189_000);
        assert_eq!(menu["items"][1]["available"], false);
        assert_eq!(menu["modifier_groups"][0]["max_select"], 2);
        // Tax class and codes are the store's, not the guest's.
        let item = menu["items"][0].as_object().expect("an item");
        assert!(!item.contains_key("tax_class_id"));
        assert!(!item.contains_key("codes"));
    }

    /// ADR-0328: the answer names the QR plan's categories in order and each dish's first one; an
    /// item that is not laid out, or is only an option, carries no category.
    #[test]
    fn the_answer_names_each_dishs_category_and_the_categories_in_order() {
        let mut effective = document();
        let menu =
            serde_json::to_value(guest_menu(&effective, None, noon(), &none())).expect("encode");
        assert_eq!(menu["categories"], json!([]), "no layout, no chips");
        assert!(menu["items"][0].get("display_category_id").is_none());

        effective["layout"] = json!({ "channels": [{
            "sales_channel": "SALES_CHANNEL_QR",
            "plan": { "categories": [{
                "display_category_id": "01HZ000000000000000000CA01",
                "name": "Fake pizza",
                "buttons": [
                    { "menu_item_id": "01HZ0000000000000000000001", "label": "Margherita" }
                ]
            }] }
        }] });
        let menu = serde_json::to_value(guest_menu(&effective, Some("ja"), noon(), &none()))
            .expect("encode");
        assert_eq!(
            menu["categories"],
            json!([{ "display_category_id": "01HZ000000000000000000CA01", "name": "Fake pizza" }])
        );
        assert_eq!(
            menu["items"][0]["display_category_id"],
            "01HZ000000000000000000CA01"
        );
        assert!(menu["items"][1].get("display_category_id").is_none());
    }

    #[test]
    fn an_item_sold_by_weight_or_at_a_typed_price_is_not_offered() {
        let mut effective = document();
        let items = effective["menu"]["channels"][0]["catalog"]["items"]
            .as_array_mut()
            .expect("items");
        for (id, codes) in [
            (
                "01HZ0000000000000000000003",
                json!({ "sold_by": "SOLD_BY_WEIGHT" }),
            ),
            (
                "01HZ0000000000000000000004",
                json!({ "open_price": { "minimum": { "currency_code": "VND", "amount_minor": 1_000 }, "maximum": { "currency_code": "VND", "amount_minor": 500_000 } } }),
            ),
        ] {
            items.push(json!({
                "menu_item_id": id,
                "display_name": "Fake by weight or typed price",
                "unit_price": { "currency_code": "VND", "amount_minor": 450_000 },
                "tax_class_id": "01HZ00000000000000000000T1",
                "codes": codes
            }));
        }
        let menu = guest_menu(&effective, None, noon(), &none());
        let offered: Vec<String> = menu
            .items
            .iter()
            .map(|item| item.menu_item_id.to_string())
            .collect();
        assert_eq!(
            offered,
            ["01HZ0000000000000000000001", "01HZ0000000000000000000002"]
        );
    }

    #[test]
    fn a_malformed_or_absent_language_reads_the_stores() {
        for asked in [None, Some(""), Some("<script>"), Some(&*"x".repeat(36))] {
            let menu = guest_menu(&document(), asked, noon(), &none());
            assert_eq!(menu.language, "vi", "{asked:?}");
        }
        let menu =
            serde_json::to_value(guest_menu(&document(), None, noon(), &none())).expect("encode");
        assert_eq!(menu["items"][0]["name"], "Bánh Margherita");
        assert_eq!(menu["modifier_groups"][0]["name"], "Thêm");
    }

    #[test]
    fn a_store_with_no_menu_or_a_broken_one_offers_nothing() {
        for effective in [json!({}), json!({ "menu": 7 }), json!(null)] {
            let menu = guest_menu(&effective, Some("en"), noon(), &none());
            assert!(menu.items.is_empty());
            assert_eq!(menu.language, "en");
        }
    }

    /// A lunch set at 99,000₫ whose one slot offers a dish sold only in the set and a salad also
    /// sold on its own, each free inside the set; the salad is sold only from 06:00 to 11:00.
    fn lunch_set() -> serde_json::Value {
        let vnd = |amount: i64| json!({ "currency_code": "VND", "amount_minor": amount });
        json!({
            "locale": { "timezone": "Asia/Ho_Chi_Minh" },
            "menu": { "channels": [{ "sales_channel": "SALES_CHANNEL_QR", "catalog": {
                "items": [{
                    "menu_item_id": "01HZ0000000000000000000010",
                    "display_name": "Lunch set",
                    "unit_price": vnd(99_000),
                    "tax_class_id": "01HZ00000000000000000000T1",
                    "modifier_group_ids": ["01HZ00000000000000000000G2"],
                    "kind": "ITEM_KIND_COMBO",
                    "modifier_assignments": [{
                        "modifier_group_id": "01HZ00000000000000000000G2",
                        "min_select": 1,
                        "max_select": 1
                    }]
                }, {
                    "menu_item_id": "01HZ0000000000000000000011",
                    "display_name": "Fried rice",
                    "unit_price": vnd(79_000),
                    "tax_class_id": "01HZ00000000000000000000T1",
                    "standalone": false
                }, {
                    "menu_item_id": "01HZ0000000000000000000012",
                    "display_name": "Garden salad",
                    "unit_price": vnd(59_000),
                    "tax_class_id": "01HZ00000000000000000000T1",
                    "availability": [{ "days": 127, "start_minute": 360, "end_minute": 660 }]
                }],
                "modifier_groups": [{
                    "modifier_group_id": "01HZ00000000000000000000G2",
                    "display_name": "Main",
                    "min_select": 0,
                    "max_select": 2,
                    "member_menu_item_ids": ["01HZ0000000000000000000011", "01HZ0000000000000000000012"],
                    "options": [
                        { "menu_item_id": "01HZ0000000000000000000011", "price": vnd(0) },
                        { "menu_item_id": "01HZ0000000000000000000012", "price": vnd(0), "preselected": true }
                    ],
                    "pricing_mode": "GROUP_PRICING_MODE_MAX"
                }]
            }}]}
        })
    }

    #[test]
    fn a_combos_slot_reads_as_the_set_prices_it_on_the_set() {
        let menu = serde_json::to_value(guest_menu(&lunch_set(), Some("en"), noon(), &none()))
            .expect("encode");
        let rule = &menu["items"][0]["modifier_rules"][0];
        // The set's own counts, not the group's.
        assert_eq!(
            (rule["min_select"].clone(), rule["max_select"].clone()),
            (json!(1), json!(1))
        );
        assert_eq!(rule["pricing_mode"], "GROUP_PRICING_MODE_MAX");
        // Each dish adds what the set says, not its own price.
        assert_eq!(rule["options"][0]["price"]["amount_minor"], 0);
        assert_eq!(rule["options"][1]["preselected"], true);
        assert_eq!(menu["items"][0]["standalone"], true);
        assert_eq!(menu["items"][0]["combo"], true);
        assert_eq!(menu["items"][2]["combo"], false);
        assert_eq!(menu["items"][1]["standalone"], false);
        assert_eq!(menu["items"][2]["standalone"], true);
    }

    #[test]
    fn a_group_authored_before_options_adds_each_members_own_price() {
        let menu = serde_json::to_value(guest_menu(&document(), Some("en"), noon(), &none()))
            .expect("encode");
        let rule = &menu["items"][0]["modifier_rules"][0];
        assert_eq!(
            (rule["min_select"].clone(), rule["max_select"].clone()),
            (json!(0), json!(2))
        );
        assert_eq!(rule["pricing_mode"], "GROUP_PRICING_MODE_SUM");
        assert_eq!(rule["options"][0]["price"]["amount_minor"], 20_000);
    }

    #[test]
    fn an_item_outside_its_windows_on_the_stores_clock_is_not_available() {
        // Noon in Ho Chi Minh City is past the salad's 11:00.
        let menu = guest_menu(&lunch_set(), Some("en"), noon(), &none());
        assert!(!menu.items[2].available);
        // 09:00 there, 02:00 UTC.
        let morning =
            Timestamp::from_milliseconds_since_epoch(1_794_967_200_000).expect("a valid instant");
        assert!(guest_menu(&lunch_set(), Some("en"), morning, &none()).items[2].available);
        // A store whose zone is unknown is not second-guessed: the edge still checks.
        let mut unknown = lunch_set();
        unknown["locale"]["timezone"] = json!("Mars/Olympus_Mons");
        assert!(guest_menu(&unknown, Some("en"), noon(), &none()).items[2].available);
    }

    #[test]
    fn a_dish_that_cannot_be_sold_now_is_shown_or_hidden_as_the_store_says() {
        let shown = guest_menu(&document(), Some("en"), noon(), &none());
        assert_eq!(shown.items.len(), 2);
        assert!(!shown.items[1].available);
        assert_eq!(shown.refresh_secs, 10, "the default (ADR-0319)");
        let mut hiding = document();
        hiding["qr"] =
            json!({ "sold_out_display": "SOLD_OUT_DISPLAY_HIDE", "menu_refresh_secs": 0 });
        let hidden = guest_menu(&hiding, Some("en"), noon(), &none());
        let offered: Vec<String> = hidden
            .items
            .iter()
            .map(|item| item.menu_item_id.to_string())
            .collect();
        assert_eq!(offered, ["01HZ0000000000000000000001"]);
        assert_eq!(hidden.refresh_secs, 0);
    }

    /// ADR-0316 decision 2: a dish sold out at the till is unavailable as an item and as an
    /// option, and the store's display hides both.
    #[test]
    fn what_the_till_sold_out_is_marked_on_the_item_and_its_options() {
        let rice: MenuItemId = "01HZ0000000000000000000011".parse().expect("an id");
        let set = BTreeSet::from([rice]);
        let menu = serde_json::to_value(guest_menu(&lunch_set(), Some("en"), noon(), &set))
            .expect("encode");
        assert_eq!(menu["items"][1]["available"], false, "the dish itself");
        let options = &menu["items"][0]["modifier_rules"][0]["options"];
        assert_eq!(options[0]["available"], false, "the set's slot");
        assert_eq!(options[1]["available"], true);
        assert_eq!(menu["items"][0]["available"], true, "the set is still sold");

        let mut hiding = lunch_set();
        hiding["qr"] = json!({ "sold_out_display": "SOLD_OUT_DISPLAY_HIDE" });
        let menu =
            serde_json::to_value(guest_menu(&hiding, Some("en"), noon(), &set)).expect("encode");
        let options = &menu["items"][0]["modifier_rules"][0]["options"];
        assert_eq!(options.as_array().map(Vec::len), Some(1), "{options}");
        assert_eq!(options[0]["menu_item_id"], "01HZ0000000000000000000012");
        assert!(
            menu["items"]
                .as_array()
                .expect("items")
                .iter()
                .all(|item| item["menu_item_id"] != "01HZ0000000000000000000011")
        );
    }

    /// ADR-0324 decision 3: the intake's bounds always, and the store's format and exponent as
    /// published, or left off where it publishes none or something that is not one.
    #[test]
    fn the_menu_says_the_bounds_and_the_published_format() {
        let plain =
            serde_json::to_value(guest_menu(&document(), None, noon(), &none())).expect("encode");
        assert_eq!(
            plain["limits"],
            json!({ "max_lines": 30, "max_line_quantity": 20 })
        );
        assert!(plain.get("number_format").is_none(), "{plain}");
        assert!(plain.get("currency_exponent").is_none(), "{plain}");
        let mut published = document();
        published["locale"]["currency_exponent"] = json!(2);
        published["locale"]["number_format"] =
            json!({ "decimal_separator": ".", "group_separator": ",", "digits_per_group": 3 });
        let menu =
            serde_json::to_value(guest_menu(&published, None, noon(), &none())).expect("encode");
        assert_eq!(menu["currency_exponent"], 2);
        assert_eq!(menu["number_format"]["group_separator"], ",");
        published["locale"]["currency_exponent"] = json!(300);
        published["locale"]["number_format"] = json!("dot");
        let menu =
            serde_json::to_value(guest_menu(&published, None, noon(), &none())).expect("encode");
        assert!(menu.get("number_format").is_none(), "{menu}");
        assert!(menu.get("currency_exponent").is_none(), "{menu}");
    }

    #[test]
    fn a_language_tag_is_letters_digits_and_hyphens() {
        assert!(well_formed("zh-Hant-TW"));
        assert!(!well_formed("en_US"));
        assert!(!well_formed("vi;q=0.9"));
    }
}
