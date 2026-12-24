// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `wording` node's shape (ADR-0273 decision 4). Fake wording only.

use serde_json::json;

use super::*;

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn arguments_are_read_from_plain_typed_and_branched_messages() {
    assert_eq!(icu_arguments("お会計"), Some(names(&[])));
    assert_eq!(icu_arguments("テーブル {label}"), Some(names(&["label"])));
    assert_eq!(
        icu_arguments("{offset, number} ms 進んでいます"),
        Some(names(&["offset"]))
    );
    assert_eq!(
        icu_arguments("{count, plural, one {# table} other {# tables on {area}}}"),
        Some(names(&["area", "count"]))
    );
    assert_eq!(
        icu_arguments("{kind, select, cash {現金} other {{name}}}"),
        Some(names(&["kind", "name"]))
    );
    assert_eq!(
        icu_arguments("{n, plural, offset:1 =0 {なし} other {#}}"),
        Some(names(&["n"]))
    );
    assert_eq!(icu_arguments("It''s '{'literal'}'"), Some(names(&[])));
    assert_eq!(icu_arguments("don't {x}"), Some(names(&["x"])));
}

#[test]
fn an_unsound_message_has_no_arguments() {
    for text in [
        "{",
        "}",
        "{name",
        "{ }",
        "{n, plural, }",
        "{n, plural, one}",
        "a } b",
    ] {
        assert_eq!(icu_arguments(text), None, "{text}");
    }
}

#[test]
fn a_text_is_bounded_and_never_markup() {
    assert!(is_text("お会計"));
    assert!(!is_text(""));
    assert!(!is_text("<b>お会計</b>"));
    assert!(!is_text("a > b"));
    assert!(!is_text("line\nbreak"));
    assert!(!is_text("{name"));
    assert!(is_text(&"字".repeat(MAX_TEXT_CHARS)));
    assert!(!is_text(&"字".repeat(MAX_TEXT_CHARS + 1)));
}

#[test]
fn languages_and_keys_are_shaped() {
    assert!(is_language("ja") && is_language("fil"));
    assert!(!is_language("JA") && !is_language("ja-JP") && !is_language("j"));
    assert!(is_key("pay.total") && is_key("settings.item.shift.blind_close.title"));
    assert!(!is_key("") && !is_key(".a") && !is_key("a..b") && !is_key("a.") && !is_key("a b"));
    assert!(!is_key(&"a".repeat(MAX_KEY_CHARS + 1)));
}

#[test]
fn the_strict_check_refuses_any_bad_entry_and_counts_texts() {
    assert!(check_texts(&json!({})).is_ok());
    assert!(check_texts(&json!({ "ja": { "pay.total": "合計" } })).is_ok());
    for bad in [
        json!([]),
        json!({ "JA": { "pay.total": "合計" } }),
        json!({ "ja": { "pay total": "合計" } }),
        json!({ "ja": { "pay.total": "<i>合計</i>" } }),
        json!({ "ja": { "pay.total": 3 } }),
    ] {
        assert_eq!(check_texts(&bad), Err(WordingRefusal::NotWording), "{bad}");
    }
    let many: serde_json::Map<String, serde_json::Value> = (0..=MAX_TEXTS)
        .map(|n| (format!("k.n{n}"), json!("x")))
        .collect();
    assert_eq!(
        check_texts(&json!({ "ja": many })),
        Err(WordingRefusal::OverLimit)
    );
    let languages: serde_json::Map<String, serde_json::Value> =
        ["aa", "bb", "cc", "dd", "ee", "ff", "gg", "hh", "ii"]
            .iter()
            .map(|tag| ((*tag).to_owned(), json!({ "k": "x" })))
            .collect();
    assert_eq!(
        check_texts(&serde_json::Value::Object(languages)),
        Err(WordingRefusal::OverLimit)
    );
}

#[test]
fn a_language_list_is_distinct_tags_up_to_its_maximum() {
    assert!(check_languages(&json!(["ja", "vi"]), 8).is_ok());
    assert_eq!(
        check_languages(&json!(["ja", "ja"]), 8),
        Err(WordingRefusal::NotWording)
    );
    assert_eq!(
        check_languages(&json!(["ja-JP"]), 8),
        Err(WordingRefusal::NotWording)
    );
    assert_eq!(
        check_languages(&json!(["ja", "vi"]), 1),
        Err(WordingRefusal::OverLimit)
    );
}

#[test]
fn the_reader_drops_only_what_it_cannot_use() {
    let node: PublishedWording = serde_json::from_value(json!({
        "till": { "ja": { "pay.total": "合計", "pay.bad": "<b>", "bad key": "x" }, "JA": { "a": "b" } },
        "console": "not texts",
        "reviewed_languages": ["ja", "ja", "xx-YY", 4],
        "from_a_newer_release": true
    }))
    .unwrap_or_default();
    assert_eq!(node.till.len(), 1);
    assert_eq!(
        node.till
            .get("ja")
            .and_then(|keyed| keyed.get("pay.total"))
            .map(String::as_str),
        Some("合計")
    );
    assert_eq!(node.till.get("ja").map(BTreeMap::len), Some(1));
    assert!(node.console.is_empty());
    assert_eq!(node.reviewed_languages, vec!["ja".to_owned()]);
}

#[test]
fn a_narrower_scope_wins_per_language_and_key() {
    let tenant = json!({ "ja": { "pay.total": "合計", "pay.change": "お釣り" }, "vi": { "pay.total": "Tổng" } });
    let store = json!({ "ja": { "pay.total": "お会計合計" } });
    let merged = merge([&tenant, &store]);
    let ja = merged.get("ja");
    assert_eq!(
        ja.and_then(|keyed| keyed.get("pay.total"))
            .map(String::as_str),
        Some("お会計合計")
    );
    assert_eq!(
        ja.and_then(|keyed| keyed.get("pay.change"))
            .map(String::as_str),
        Some("お釣り")
    );
    assert_eq!(merged.get("vi").map(BTreeMap::len), Some(1));
}
