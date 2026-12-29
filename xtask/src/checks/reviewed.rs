// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The review report: which documents nobody has reviewed for two releases
//! (`docs/engineering-guide.md` §12b).
//!
//! A report and not a gate. A gate would be answered by moving the date, and a date moved without
//! reading the document tells the next reader something false.
//!
//! # Scope
//!
//! The Markdown files under `docs/` and at the root whose header carries `Last reviewed`. An ADR and
//! an archived document record a moment and are not reviewed again.

use std::path::Path;
use std::process::Command;

use super::{Error, repo_root};
use crate::Finding;

/// What a header line holds before its date.
const LABEL: &str = "**Last reviewed**";

/// How many lines from the top the header may be.
const HEADER_LINES: usize = 15;

/// The date a document's header says it was last reviewed, as `YYYY-MM-DD`.
#[must_use]
pub fn reviewed_on(contents: &str) -> Option<&str> {
    let line = contents
        .lines()
        .take(HEADER_LINES)
        .find(|line| line.contains(LABEL))?;
    let (_, after) = line.split_once(LABEL)?;
    let date = after.trim_start().get(..10)?;
    date.bytes()
        .enumerate()
        .all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
        .then_some(date)
}

/// Whether the report reads `path`.
#[must_use]
pub fn in_scope(path: &str) -> bool {
    let markdown = Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "md");
    markdown
        && !path.starts_with("docs/adr/")
        && !path.starts_with("docs/archive/")
        && (path.starts_with("docs/") || !path.contains('/'))
}

/// The day the release before the last was cut, from `git for-each-ref`'s `<tag> <day>` lines, newest
/// first. A document reviewed before it has gone two releases without a review. `None` with fewer than
/// two releases.
#[must_use]
pub fn two_releases_ago(tags: &str) -> Option<&str> {
    tags.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(tag, _)| {
            tag.strip_prefix('v')
                .is_some_and(|version| version.starts_with(|first: char| first.is_ascii_digit()))
        })
        .map(|(_, day)| day)
        .nth(1)
}

/// The documents reviewed before `since`, oldest first, as `(day, path)`.
#[must_use]
pub fn unreviewed<'a>(files: &'a [(String, String)], since: &str) -> Vec<(&'a str, &'a str)> {
    let mut late: Vec<_> = files
        .iter()
        .filter(|(path, _)| in_scope(path))
        .filter_map(|(path, contents)| Some((reviewed_on(contents)?, path.as_str())))
        .filter(|(day, _)| *day < since)
        .collect();
    late.sort_unstable();
    late
}

/// What `git <args>` prints, run at `root`.
fn git(root: &Path, args: &[&str]) -> Result<String, Error> {
    let output = Command::new("git").args(args).current_dir(root).output()?;
    if !output.status.success() {
        return Err(format!("git {} failed", args.join(" ")).into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Prints the documents to review. Never a finding: see the module's own note.
///
/// # Errors
///
/// When `git` cannot list the tags or the files.
pub fn run(_args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let tags = git(
        &root,
        &[
            "for-each-ref",
            "refs/tags",
            "--sort=-creatordate",
            "--format=%(refname:short) %(creatordate:short)",
        ],
    )?;
    let Some(since) = two_releases_ago(&tags) else {
        println!("fewer than two release tags in this checkout: nothing to compare with");
        return Ok(Vec::new());
    };
    let files: Vec<(String, String)> = git(&root, &["ls-files", "*.md"])?
        .lines()
        .filter(|path| in_scope(path))
        .filter_map(|path| {
            let contents = std::fs::read_to_string(root.join(path)).ok()?;
            Some((path.to_owned(), contents))
        })
        .collect();
    let late = unreviewed(&files, since);
    println!(
        "{} document(s) last reviewed before {since}, two releases ago:",
        late.len()
    );
    for (day, path) in late {
        println!("  {day}  {path}");
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::{in_scope, reviewed_on, two_releases_ago, unreviewed};

    const HEADER: &str = "# A guide\n\n**Status** Accepted · **Last reviewed** 2026-08-18\n";

    #[test]
    fn the_date_is_read_from_the_header_alone() {
        assert_eq!(reviewed_on(HEADER), Some("2026-08-18"));
        assert_eq!(reviewed_on("# A guide\n\nNo header.\n"), None);
        assert_eq!(reviewed_on("**Last reviewed** soon, we hope\n"), None);
        let quoted_later = format!("{}{HEADER}", "text\n".repeat(20));
        assert_eq!(reviewed_on(&quoted_later), None);
    }

    #[test]
    fn a_release_is_a_version_tag_and_two_are_needed() {
        let tags =
            "a-snapshot 2026-12-29\nv0.14.0 2026-09-25\nvendor 2026-09-20\nv0.13.0 2026-09-01\n";
        assert_eq!(two_releases_ago(tags), Some("2026-09-01"));
        assert_eq!(two_releases_ago("v0.1.0 2026-01-01\n"), None);
    }

    #[test]
    fn a_decision_record_and_an_archived_document_are_not_reviewed_again() {
        for path in [
            "docs/ui-ux.md",
            "docs/guides/quickstart.md",
            "CONTRIBUTING.md",
        ] {
            assert!(in_scope(path), "{path}");
        }
        for path in [
            "docs/adr/0001-one.md",
            "docs/archive/vi/old.md",
            "crates/pos-core/README.md",
            "docs/openapi.json",
        ] {
            assert!(!in_scope(path), "{path}");
        }
    }

    #[test]
    fn the_oldest_review_is_listed_first_and_a_recent_one_is_not_listed() {
        let file =
            |path: &str, day: &str| (path.to_owned(), format!("# T\n\n**Last reviewed** {day}\n"));
        let files = [
            file("docs/new.md", "2026-09-01"),
            file("docs/old.md", "2026-08-18"),
            file("docs/older.md", "2026-05-01"),
            file("docs/adr/0001-one.md", "2026-01-01"),
        ];
        assert_eq!(
            unreviewed(&files, "2026-09-01"),
            [
                ("2026-05-01", "docs/older.md"),
                ("2026-08-18", "docs/old.md")
            ]
        );
    }
}
