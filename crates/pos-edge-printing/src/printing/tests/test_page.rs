// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The page a manager prints to check a printer.

use super::super::test_page_document;
use super::{device, lines_of};
use crate::app::EdgeSession;
use pos_proto::devices::DeviceKind;

const PRINTED_AT: &str = "2026-12-29 10:00";

/// The page's lines at a store with these languages, on a box that draws ASCII and what `fonts`
/// says it does.
fn page(display: Option<&str>, country: Option<&str>, fonts: fn(char) -> bool) -> Vec<String> {
    let session = EdgeSession {
        display_language: display.map(str::to_owned),
        country_language: country.map(str::to_owned),
        ..EdgeSession::bootstrap()
    };
    let printer = device(1, DeviceKind::Printer, None);
    let document = test_page_document(&session, &printer, PRINTED_AT, |text| {
        text.chars().all(|c| c.is_ascii() || fonts(c))
    });
    lines_of(&document).into_iter().map(str::to_owned).collect()
}

#[test]
fn a_japanese_store_reads_its_test_page_in_japanese_and_sees_its_own_script() {
    let page = page(Some("ja"), Some("ja"), |_| true);
    assert_eq!(
        page,
        [
            "プリンターテスト",
            "プリンター: Printer",
            "接続先: 192.0.2.1:9100",
            "印刷日時: 2026-12-29 10:00",
            "文字見本 (ja): 寿司かなカナ",
        ],
        "one language is sampled once"
    );
}

#[test]
fn a_box_with_no_font_for_the_script_says_so_in_words_it_can_print() {
    let page = page(Some("ja"), None, |_| false);
    assert!(page.iter().all(|line| line.is_ascii()), "{page:?}");
    assert_eq!(page[0], "PRINTER TEST");
    assert_eq!(
        page.last().map(String::as_str),
        Some("Text sample (ja): no font on this store PC, so it will not print")
    );
}

#[test]
fn the_countrys_language_is_sampled_beside_the_display_language() {
    // Its fonts have Vietnamese and no Thai.
    let page = page(Some("vi"), Some("th"), |c| {
        !('\u{e00}'..='\u{e7f}').contains(&c)
    });
    assert_eq!(page[0], "IN THỬ MÁY IN");
    assert_eq!(page[4], "Chữ mẫu (vi): ệỗưừẩ");
    assert_eq!(
        page[5],
        "Chữ mẫu (th): máy tính cửa hàng không có phông chữ này nên không in được"
    );
}

#[test]
fn a_store_in_english_needs_no_sample() {
    assert_eq!(page(Some("en"), Some("en"), |_| false).len(), 4);
    assert_eq!(page(None, None, |_| false).len(), 4);
}
