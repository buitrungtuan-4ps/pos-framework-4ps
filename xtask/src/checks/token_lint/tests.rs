// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use super::{
    Counts, Hit, Kind, Table, compare, count, hits, lowered, parse_baseline, render_baseline,
};

fn kinds(found: &[Hit]) -> Vec<(Kind, String)> {
    found
        .iter()
        .map(|hit| (hit.kind, hit.text.clone()))
        .collect()
}

fn table(entries: &[(&str, &[(Kind, usize)])]) -> Table {
    entries
        .iter()
        .map(|(file, counts)| {
            (
                (*file).to_owned(),
                counts.iter().copied().collect::<Counts>(),
            )
        })
        .collect()
}

#[test]
fn a_class_list_is_read_for_each_kind() {
    let source =
        r#"<div class="min-h-[56px] terminal:grid-cols-[1fr_20rem] z-10 bg-black text-ink p-2">"#;
    assert_eq!(
        kinds(&hits("ui/src/a.tsx", source)),
        [
            (Kind::Arbitrary, "min-h-[56px]".to_owned()),
            (Kind::Arbitrary, "terminal:grid-cols-[1fr_20rem]".to_owned()),
            (Kind::ZIndex, "z-10".to_owned()),
            (Kind::Colour, "bg-black".to_owned()),
        ]
    );
}

#[test]
fn arbitrary_variants_count_and_tokens_by_reference_do_not() {
    let found = hits(
        "ui/src/a.tsx",
        r#"const c = "[&_button]:min-h-touch data-[over]:bg-surface z-(--z-bar) max-h-(--size-sheet-max-block) tablet:[grid-auto-flow:dense] bg-[#fff]/50";"#,
    );
    assert_eq!(
        kinds(&found),
        [
            (Kind::Arbitrary, "[&_button]:min-h-touch".to_owned()),
            (Kind::Arbitrary, "data-[over]:bg-surface".to_owned()),
            (Kind::Arbitrary, "tablet:[grid-auto-flow:dense]".to_owned()),
            (Kind::Arbitrary, "bg-[#fff]/50".to_owned()),
        ]
    );
}

#[test]
fn code_and_comments_are_not_class_lists() {
    let source = "\
// A 56px key, z-10 in a comment, #fff.
/* min-h-[56px] */
const first = items[0];
const map = { [key]: 1, [OTHER]: 2 };
const ratio = width / 2 / 3;
const pattern = /[\"']56px/g;
const done = \"ok\";
const word = new RegExp(\"[a-z_]+(?:\\\\.[a-z_]+)*\");
const host = \"[::1]\"; const none = \"[]\"; const pick = \"[^x]|y\";
";
    assert!(hits("ui/src/a.ts", source).is_empty());
}

#[test]
fn jsx_closing_tags_do_not_hide_the_strings_after_them() {
    let source = "<p>{t(\"a\")}</p><Icon size={x} /><i class=\"z-50\" />";
    assert_eq!(
        kinds(&hits("ui/src/a.tsx", source)),
        [(Kind::ZIndex, "z-50".to_owned())]
    );
}

#[test]
fn templates_are_read_piece_by_piece_and_their_code_is_lexed() {
    let source = "const c = `px-2 ${active() ? \"z-20\" : `min-w-[3rem]`} h-[85dvh]`;";
    assert_eq!(
        kinds(&hits("ui/src/a.tsx", source)),
        [
            (Kind::ZIndex, "z-20".to_owned()),
            (Kind::Arbitrary, "min-w-[3rem]".to_owned()),
            (Kind::Arbitrary, "h-[85dvh]".to_owned()),
        ]
    );
}

#[test]
fn colour_and_size_literals_in_strings_count() {
    let source = r##"const q = "(min-width: 48rem)"; const c = "#1a2b3c"; const o = "oklch(0.5 0.1 20)"; const n = "#root"; const k = "h1";"##;
    assert_eq!(
        kinds(&hits("ui/src/a.ts", source)),
        [
            (Kind::Size, "48rem".to_owned()),
            (Kind::Colour, "#1a2b3c".to_owned()),
            (Kind::Colour, "oklch(".to_owned()),
        ]
    );
}

#[test]
fn an_inline_style_counts_once_per_attribute() {
    let source = "<div style={{ width: w() }} /><span style=\"color: red\" />\nconst style = 1;";
    let found = hits("ui/src/a.tsx", source);
    assert_eq!(count(&found).get(&Kind::InlineStyle), Some(&2));
}

#[test]
fn a_stylesheet_is_read_declaration_by_declaration() {
    let source = "\
@custom-variant bill-wide {
  @container bill (min-width: 36rem) { @slot; }
}
/* outline: 9px */
:focus-visible {
  outline: 2px solid var(--color-focus);
  background: #fff;
  z-index: 3;
  margin: 0;
}
@apply z-10;
";
    let found = hits("ui/src/app.css", source);
    assert_eq!(
        kinds(&found),
        [
            (Kind::Size, "2px".to_owned()),
            (Kind::Colour, "#fff".to_owned()),
            (Kind::ZIndex, "3".to_owned()),
            (Kind::ZIndex, "z-10".to_owned()),
        ]
    );
    assert_eq!(found[0].line, 6);
}

#[test]
fn generated_and_test_files_are_skipped() {
    let source = "const c = \"z-10\";";
    assert!(hits("ui/src/api/generated/edge.d.ts", source).is_empty());
    assert!(hits("dashboard/src/a.test.tsx", source).is_empty());
    assert!(hits("ui/src/a.json", source).is_empty());
}

#[test]
fn the_baseline_reads_back_what_it_wrote() {
    let written = table(&[
        ("dashboard/src/a.tsx", &[(Kind::Size, 2)]),
        (
            "ui/src/b.tsx",
            &[(Kind::Arbitrary, 3), (Kind::InlineStyle, 1)],
        ),
    ]);
    assert_eq!(
        parse_baseline(&render_baseline(&written)).expect("parse"),
        written
    );
    assert!(parse_baseline("[other]\n").is_err());
    assert!(parse_baseline("[files]\n\"a\" = { nope = 1 }\n").is_err());
    assert!(parse_baseline("[files]\n\"a\" = { size = -1 }\n").is_err());
    let zero = table(&[("ui/src/c.tsx", &[(Kind::Size, 0)])]);
    assert!(
        parse_baseline(&render_baseline(&zero))
            .expect("parse")
            .is_empty()
    );
}

#[test]
fn a_count_must_equal_its_baseline() {
    let found = hits("ui/src/a.tsx", r#"<i class="z-10 z-20" />"#);
    let two: Counts = [(Kind::ZIndex, 2)].into_iter().collect();
    let one: Counts = [(Kind::ZIndex, 1)].into_iter().collect();
    let three: Counts = [(Kind::ZIndex, 3)].into_iter().collect();
    assert!(compare("ui/src/a.tsx", &found, Some(&two)).is_empty());
    let above = compare("ui/src/a.tsx", &found, Some(&one));
    assert!(
        above.len() == 1 && above[0].message.contains("above") && above[0].message.contains("z-20")
    );
    let below = compare("ui/src/a.tsx", &found, Some(&three));
    assert!(below.len() == 1 && below[0].message.contains("--write-baseline"));
    assert_eq!(compare("ui/src/a.tsx", &found, None).len(), 1);
}

#[test]
fn writing_the_baseline_never_raises_a_front_ends_total() {
    let current = table(&[("ui/src/Pay.tsx", &[(Kind::Size, 4)])]);
    let split = table(&[
        ("ui/src/pay/Cash.tsx", &[(Kind::Size, 1)]),
        ("ui/src/pay/Split.tsx", &[(Kind::Size, 2)]),
    ]);
    assert_eq!(lowered(&current, &split), Ok(split.clone()));
    let grown = table(&[("ui/src/Pay.tsx", &[(Kind::Size, 5)])]);
    assert!(lowered(&current, &grown).is_err());
    let other_front_end = table(&[("dashboard/src/x.tsx", &[(Kind::Size, 1)])]);
    assert!(lowered(&current, &other_front_end).is_err());
    assert_eq!(lowered(&Table::new(), &grown), Ok(grown.clone()));
}
