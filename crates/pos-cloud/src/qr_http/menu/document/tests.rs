// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use std::io::Write as _;

use serde_json::{Value, json};

use super::super::GuestMenu;
use super::{document, region};

const VND: &str = "SYMBOL_POSITION_AFTER";

/// A menu answer, as `GET /v1/qr/menu` writes it, read back.
fn menu(answer: &Value) -> GuestMenu {
    serde_json::from_value(answer.clone()).expect("a menu answer")
}

fn id(kind: char, n: usize) -> String {
    format!("01J0000000000000000000{kind}{n:03}")
}

fn dish(n: usize, name: &str, category: Option<usize>) -> Value {
    let mut item = json!({
        "menu_item_id": id('D', n), "name": name,
        "unit_price": { "currency_code": "VND", "amount_minor": 45_000 + 5_000 * (n % 30) },
        "available": !n.is_multiple_of(17), "standalone": true, "combo": false,
        "modifier_group_ids": [], "modifier_rules": [],
    });
    if let Some(category) = category {
        item["display_category_id"] = json!(id('K', category));
    }
    item
}

/// `dishes` dishes in `categories` categories of equal size, every seventeenth sold out, priced in
/// VND as a Vietnamese store publishes it: the perf script's made-up fixture (ADR-0330 decision 8).
fn answer(dishes: usize, categories: usize) -> Value {
    let per = dishes.div_ceil(categories.max(1));
    json!({
        "language": "en", "languages": ["en", "ja", "vi"], "refresh_secs": 10,
        "limits": { "max_lines": 30, "max_line_quantity": 20 },
        "number_format": { "decimal_separator": ",", "group_separator": ".", "digits_per_group": 3,
            "currency_symbol": "₫", "symbol_position": VND },
        "currency_exponent": 0,
        "items": (1..=dishes)
            .map(|n| dish(n, &format!("Demo dish {n:02}"), (categories > 0).then(|| (n - 1) / per + 1)))
            .collect::<Vec<_>>(),
        "categories": (1..=categories)
            .map(|n| json!({ "display_category_id": id('K', n), "name": format!("Demo category {n}") }))
            .collect::<Vec<_>>(),
        "modifier_groups": [],
    })
}

#[test]
fn the_region_draws_what_menu_js_draws_in_the_same_elements() {
    let mut answer = answer(3, 1);
    answer["language"] = json!("vi-VN");
    let html = region(&menu(&answer), "vi").expect("a published format");
    assert!(html.starts_with("<h1>Thực đơn</h1>"), "{html}");
    assert!(html.contains("<nav aria-label="), "{html}");
    assert!(html.contains(&format!(
        "<a data-focus=\"c:{0}\" href=\"#c-{0}\">Demo category 1</a>",
        id('K', 1)
    )));
    assert!(html.contains(&format!("<h2 id=\"c-{}\">Demo category 1</h2>", id('K', 1))));
    assert!(html.contains(&format!(
        "<div class=\"item\" aria-disabled=\"false\" data-menu-item-id=\"{0}\"><span>Demo dish 01</span><span class=\"muted\"></span><span class=\"muted\">50.000₫</span><button data-focus=\"add:{0}\" aria-label=\"Thêm: Demo dish 01\" disabled>Thêm</button></div>",
        id('D', 1)
    )), "{html}");
    assert_eq!(
        html.matches(" disabled>").count(),
        3,
        "every Add waits for the table's read"
    );
    assert!(html.ends_with("<p class=\"muted\" role=\"status\" hidden>Không có món nào khớp.</p>"));
}

/// WCAG 3.1.2: a Korean menu under English words is marked Korean, name by name.
#[test]
fn a_menu_in_another_language_marks_each_name_with_it() {
    let mut answer = answer(1, 1);
    answer["language"] = json!("ko");
    let html = region(&menu(&answer), "en").expect("a published format");
    let own = "lang=\"ko\" dir=\"auto\"";
    assert_eq!(
        html.matches(own).count(),
        3,
        "the chip, the heading and the dish: {html}"
    );
    assert!(
        html.contains(&format!("<span {own}>Demo dish 01</span>")),
        "{html}"
    );
}

#[test]
fn a_sold_out_dish_says_so_and_dishes_under_no_category_come_last() {
    let mut answer = answer(17, 1);
    answer["items"][0]
        .as_object_mut()
        .expect("an item")
        .remove("display_category_id");
    let html = region(&menu(&answer), "en").expect("a published format");
    assert!(html.contains(&format!(
        "aria-disabled=\"true\" data-menu-item-id=\"{}\"><span>Demo dish 17</span><span class=\"muted\"></span><span class=\"muted\">Sold out</span>",
        id('D', 17)
    )));
    let first = html.find("Demo dish 01").expect("listed");
    let seventeenth = html.find("Demo dish 17").expect("listed");
    assert!(
        first > seventeenth,
        "the dish under no category is listed after the others"
    );
}

#[test]
fn catalogue_text_is_escaped_and_options_are_not_listed_on_their_own() {
    let mut answer = answer(2, 0);
    answer["items"][0]["name"] = json!("<script>alert(\"x\")</script> & 'co'");
    answer["items"][1]["standalone"] = json!(false);
    let html = region(&menu(&answer), "en").expect("a published format");
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; &#39;co&#39;"));
    assert!(
        !html.contains("Demo dish 02"),
        "an option is offered under its dish only"
    );
    assert!(!html.contains("<nav"), "no categories, no chips");
}

#[test]
fn no_published_format_draws_nothing_and_no_dish_says_so() {
    let mut unformatted = answer(2, 0);
    unformatted
        .as_object_mut()
        .expect("an answer")
        .remove("number_format");
    assert_eq!(region(&menu(&unformatted), "en"), None);
    let empty = region(&menu(&answer(0, 0)), "en").expect("a published format");
    assert!(empty.contains("Nothing can be ordered from the table right now."));
    assert!(!empty.contains("type=\"search\""));
}

#[test]
fn the_document_is_the_shell_with_the_region_tagged_inside() {
    let shell = crate::qr_http::page::index();
    let html = document(shell, "<h1>Menu</h1>", "ja", "ja", "\"abc\"");
    assert!(html.contains("<html lang=\"ja\">"));
    assert!(
        !html.contains("<title>Menu</title>"),
        "the title is in the page's language"
    );
    assert!(html.contains(
        "<section id=\"menu\" data-menu-tag=\"&quot;abc&quot;\" data-menu-language=\"ja\"><h1>Menu</h1></section>"
    ));
    assert!(
        !html.contains("<script>"),
        "no inline script: the policy forbids it"
    );
}

/// ADR-0330 decision 9: the drawn document is data with a budget of its own, for the 96-dish
/// fixture in six categories: at most 40,960 bytes raw and 6,144 gzip, compressed as `page.rs`
/// counts the page's own files.
#[test]
fn the_drawn_document_stays_within_its_budget() {
    const RAW_MAX: usize = 40 * 1024;
    const GZIP_MAX: usize = 6 * 1024;
    let shell = crate::qr_http::page::index();
    let drawn = region(&menu(&answer(96, 6)), "en").expect("a published format");
    let html = document(
        shell,
        &drawn,
        "en",
        "en",
        "\"0123456789abcdef0123456789abcdef\"",
    );
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(html.as_bytes()).expect("compress");
    let gzip = encoder.finish().expect("compress").len();
    assert!(
        html.len() <= RAW_MAX,
        "{} bytes raw, over {RAW_MAX}",
        html.len()
    );
    assert!(gzip <= GZIP_MAX, "{gzip} bytes gzip, over {GZIP_MAX}");
}

/// The perf script's 96-dish fixture, the menu answer it serves (ADR-0330 decision 8).
const PERF_MENU: &str = include_str!("../../../../../../ui/perf/guest-menu-96.json");
/// The `ETag` the perf script's menu answer carries, which the drawn page is tagged with.
const PERF_TAG: &str = "\"perf-fixture-96\"";
/// Where the perf script reads the page the cloud draws at a store address, from the repository root.
const PERF_PAGE: &str = "ui/perf/guest-store-page.html";

/// The page `ui/perf/guest-first-load.mjs` serves at the store address is what the cloud draws for
/// its fixture, so the measure is of the real document. Regenerate it with
/// `POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-cloud --lib perf_store_page`.
#[test]
fn the_perf_store_page_is_what_the_cloud_draws() {
    let answer: Value = serde_json::from_str(PERF_MENU).expect("the perf fixture");
    let drawn = region(&menu(&answer), "en").expect("a published format");
    let html = document(crate::qr_http::page::index(), &drawn, "en", "en", PERF_TAG);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(PERF_PAGE);
    if std::env::var("POS_UPDATE_SNAPSHOTS").is_ok() {
        std::fs::write(&path, &html).expect("write the perf store page");
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == html,
        "{PERF_PAGE} is not what the cloud draws. Regenerate it:\
         \n    POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-cloud --lib perf_store_page\n"
    );
}
