// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The index of decisions, `docs/adr/README.md`, says of each record what the record says of itself:
//! one row per record, with the status in the record's own header.
//!
//! Compared are the first word (Accepted, Proposed or Superseded) and, for a superseded record, the
//! record that replaced it. A row may say more, such as what a later record amended.

use std::collections::BTreeMap;

use crate::Finding;

/// The index.
pub(super) const INDEX: &str = "docs/adr/README.md";

/// A status reduced to what must agree: its first word, and for `Superseded` the four digits of the
/// record that replaced it.
fn standing(status: &str) -> String {
    let word: String = status
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    if word != "Superseded" {
        return word;
    }
    let by: String = status
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take(4)
        .collect();
    format!("{word} by {by}")
}

/// The status in a record's header, after `**Status**`.
pub(super) fn of_record(text: &str) -> Option<&str> {
    let line = text.lines().find(|line| line.starts_with("**Status**"))?;
    line.strip_prefix("**Status**").map(str::trim)
}

/// The number and status of an index row, `| [NNNN](…) | … | <status> |`.
fn row(line: &str) -> Option<(u32, &str)> {
    let number = line.strip_prefix("| [")?.get(..4)?.parse().ok()?;
    let status = line.trim_end().strip_suffix('|')?.rsplit('|').next()?;
    Some((number, status.trim()))
}

/// One finding per record whose row is missing, repeated, or says another status than its header.
/// `records` is each record's number, file name and header status.
#[must_use]
pub(super) fn findings(
    records: &BTreeMap<u32, (String, Option<String>)>,
    index: &str,
) -> Vec<Finding> {
    let mut rows: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for (number, status) in index.lines().filter_map(row) {
        rows.entry(number).or_default().push(status);
    }
    let mut findings = Vec::new();
    for (number, (file, status)) in records {
        let message = match (rows.get(number).map(Vec::as_slice), status) {
            (_, None) => format!("{file} has no `**Status**` line"),
            (None, _) => format!("has no row for {file}"),
            (Some([said]), Some(status)) if standing(said) == standing(status) => continue,
            (Some([said]), Some(status)) => format!(
                "says {file} is `{}`, but the record says `{}`",
                standing(said),
                standing(status)
            ),
            (Some(several), _) => format!("has {} rows for {file}", several.len()),
        };
        findings.push(
            Finding::new(INDEX, "gen-docs", message)
                .with_hint("give each record one row, with the status its own header has"),
        );
    }
    findings
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{findings, of_record, standing};

    #[test]
    fn a_status_is_its_first_word_and_what_replaced_it() {
        assert_eq!(standing("Accepted 2026-12-03 under …"), "Accepted");
        assert_eq!(standing("Accepted; superseded in part by 0002"), "Accepted");
        assert_eq!(
            standing("Superseded by [ADR-0067](0067-x.md)"),
            "Superseded by 0067"
        );
        assert_eq!(standing("Superseded by 0067"), "Superseded by 0067");
        assert_eq!(
            of_record("# T\n\n**Status** Proposed · **Owner** x\n"),
            Some("Proposed · **Owner** x")
        );
    }

    #[test]
    fn a_row_that_is_missing_repeated_or_out_of_date_is_a_finding() {
        let record = |status: &str| ("a.md".to_owned(), Some(status.to_owned()));
        let records = BTreeMap::from([
            (1, record("Accepted · **Owner** x")),
            (2, record("Superseded by [ADR-0001](a.md)")),
            (3, record("Accepted")),
            (4, record("Accepted")),
            (5, ("b.md".to_owned(), None)),
        ]);
        let index = "| ID | Decision | Status |\n|---|---|---|\n\
                     | [0001](a.md) | One: `a \\| b` | Accepted; amended by 0004 |\n\
                     | [0002](a.md) | Two | Accepted |\n\
                     | [0003](a.md) | Three | Accepted |\n| [0003](a.md) | Three | Accepted |\n";
        let messages: Vec<String> = findings(&records, index)
            .into_iter()
            .map(|finding| finding.message)
            .collect();
        assert_eq!(
            messages,
            [
                "says a.md is `Accepted`, but the record says `Superseded by 0001`",
                "has 2 rows for a.md",
                "has no row for a.md",
                "b.md has no `**Status**` line",
            ]
        );
    }
}
