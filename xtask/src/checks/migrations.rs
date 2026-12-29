// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Holds the two database schemas to
//! [ADR-0350](../../../docs/adr/0350-each-database-is-built-from-one-baseline-and-a-ledger-says-what-was-applied.md)
//! decisions 8 and 9.
//!
//! Each tier has one baseline, `0001_baseline.sql`. **Until launch** a correction is made in it, and a
//! numbered file after it is refused: it would keep a shape nobody needs. **From launch**, which is the file
//! `FROZEN` beside it, every file on the base branch is immutable, because a store that was offline for weeks
//! has run it; a change is the next numbered file, and it adds. `DROP TABLE`, `DROP COLUMN` and `RENAME`
//! are a break dressed as a change, and pass only with the reviewed marker line.
//!
//! Always, a file runs once inside the runner's own transaction, so it opens none and builds no index
//! concurrently. That each runner applies exactly the files on disk, in order, is a test in its own crate.

use super::{Error, base_ref, read_at_ref, repo_root};
use crate::Finding;

/// The tiers' schema directories.
const SCHEMA_DIRS: &[&str] = &[
    "crates/adapters/store-sqlite/migrations",
    "crates/adapters/store-postgres/migrations",
];

/// Stands in a schema directory from launch on.
const FROZEN: &str = "FROZEN";

/// The exact line a migration must carry to opt a reviewed destructive change past the gate.
const ESCAPE_HATCH: &str = "-- migrations:allow-destructive";

/// Statements that drop or rename schema — the changes an offline edge cannot survive.
const DESTRUCTIVE: &[&str] = &["DROP TABLE", "DROP COLUMN", "RENAME TO", "RENAME COLUMN"];

/// What a file may not contain, since it runs once inside the runner's transaction.
const NOT_IN_A_TRANSACTION: &[&str] = &["BEGIN;", "COMMIT;", "ROLLBACK;", "CONCURRENTLY"];

/// One schema file: its name, its text, and its text on the base branch if it is there.
struct SchemaFile {
    name: String,
    current: String,
    base: Option<String>,
}

/// Checks both tiers.
pub fn run(args: &[String]) -> Result<Vec<Finding>, Error> {
    let base = base_ref(args);
    let root = repo_root();
    let mut findings = Vec::new();
    for dir in SCHEMA_DIRS {
        let mut names: Vec<String> = std::fs::read_dir(root.join(dir))?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".sql"))
            .collect();
        names.sort();
        let mut files = Vec::with_capacity(names.len());
        for name in names {
            files.push(SchemaFile {
                current: std::fs::read_to_string(root.join(dir).join(&name))?,
                base: read_at_ref(&root, &base, &format!("{dir}/{name}"))?,
                name,
            });
        }
        let frozen = root.join(dir).join(FROZEN).exists();
        if !frozen && read_at_ref(&root, &base, &format!("{dir}/{FROZEN}"))?.is_some() {
            findings.push(finding(
                dir,
                FROZEN,
                "the schema's launch marker was removed",
                "stores run this schema: its files stay as they are, and a change is a new numbered file",
            ));
        }
        findings.extend(judge(dir, frozen, &files));
    }
    Ok(findings)
}

fn finding(dir: &str, name: &str, message: &str, hint: &str) -> Finding {
    Finding::new(format!("{dir}/{name}"), "migrations", message.to_owned()).with_hint(hint)
}

/// What is wrong with one tier's files.
fn judge(dir: &str, frozen: bool, files: &[SchemaFile]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (file, number) in files.iter().zip(1..) {
        let mut wrong = |message: &str, hint: &str| {
            findings.push(finding(dir, &file.name, message, hint));
        };
        if !file.name.starts_with(&format!("{number:04}_")) {
            wrong(
                "the schema's files are not numbered from 0001 without a gap",
                "name it with the next number",
            );
        }
        if !frozen && number > 1 {
            wrong(
                "a numbered file after the baseline, before launch",
                "make the change in 0001_baseline.sql; a database built from the earlier text is built again",
            );
        }
        if frozen && file.base.as_ref().is_some_and(|base| *base != file.current) {
            wrong(
                "a shipped schema file was edited",
                "it is immutable from launch; add the next numbered file: a store that was offline has \
                 run the old text",
            );
        }
        for pattern in hits(&file.current, NOT_IN_A_TRANSACTION) {
            wrong(
                &format!("`{pattern}` in a schema file"),
                "each file runs once, inside the runner's own transaction",
            );
        }
        for pattern in destructive_hits(&file.current) {
            wrong(
                &format!("destructive statement `{pattern}`"),
                "retire a column or table by deprecating it over two releases, not by dropping it; if this \
                 is genuinely necessary add the reviewed `-- migrations:allow-destructive` marker to the \
                 file",
            );
        }
    }
    findings
}

/// The destructive statements a migration contains, ignoring `--` comments and honouring the
/// escape-hatch marker. Returns each matched pattern once.
fn destructive_hits(sql: &str) -> Vec<&'static str> {
    if sql.lines().any(|line| line.trim() == ESCAPE_HATCH) {
        return Vec::new();
    }
    hits(sql, DESTRUCTIVE)
}

/// Which of `patterns` the file's code contains, each once. Only what stands before an inline `--` comment
/// counts, so a comment may name one.
fn hits(sql: &str, patterns: &[&'static str]) -> Vec<&'static str> {
    let mut found = Vec::new();
    for line in sql.lines() {
        let code = line.split("--").next().unwrap_or("").to_uppercase();
        for &pattern in patterns {
            // `BEGIN;` opens a transaction; the `BEGIN` of a function's body has no semicolon.
            if code.contains(pattern) && !found.contains(&pattern) {
                found.push(pattern);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{SchemaFile, destructive_hits, judge};

    fn file(name: &str, current: &str, base: Option<&str>) -> SchemaFile {
        SchemaFile {
            name: name.to_owned(),
            current: current.to_owned(),
            base: base.map(ToOwned::to_owned),
        }
    }

    fn messages(frozen: bool, files: &[SchemaFile]) -> Vec<String> {
        judge("dir", frozen, files)
            .into_iter()
            .map(|finding| finding.message)
            .collect()
    }

    #[test]
    fn until_launch_the_baseline_is_edited_and_nothing_follows_it() {
        let edited = file(
            "0001_baseline.sql",
            "CREATE TABLE b (x INT);",
            Some("CREATE TABLE a (x INT);"),
        );
        assert!(messages(false, &[edited]).is_empty());
        let found = messages(
            false,
            &[
                file("0001_baseline.sql", "", None),
                file("0002_more.sql", "CREATE TABLE c (x INT);", None),
            ],
        );
        assert_eq!(found, ["a numbered file after the baseline, before launch"]);
    }

    #[test]
    fn from_launch_a_file_is_immutable_and_a_change_is_the_next_one() {
        let next = [
            file("0001_baseline.sql", "same", Some("same")),
            file("0002_more.sql", "CREATE TABLE c (x INT);", None),
        ];
        assert!(messages(true, &next).is_empty());
        let edited = [file("0001_baseline.sql", "other", Some("same"))];
        assert_eq!(
            messages(true, &edited),
            ["a shipped schema file was edited"]
        );
        let gap = [
            file("0001_baseline.sql", "same", Some("same")),
            file("0003_more.sql", "", None),
        ];
        assert_eq!(
            messages(true, &gap),
            ["the schema's files are not numbered from 0001 without a gap"]
        );
    }

    #[test]
    fn a_file_opens_no_transaction_and_a_function_body_may_begin() {
        let sql =
            "AS $$\nBEGIN\n    NULL;\nEND;\n$$;\nCREATE INDEX CONCURRENTLY i ON t (x);\nCOMMIT;";
        let found = messages(false, &[file("0001_baseline.sql", sql, None)]);
        assert_eq!(
            found,
            [
                "`CONCURRENTLY` in a schema file",
                "`COMMIT;` in a schema file"
            ]
        );
    }

    #[test]
    fn a_dropped_table_is_flagged() {
        assert_eq!(destructive_hits("DROP TABLE events;"), vec!["DROP TABLE"]);
    }

    #[test]
    fn a_renamed_column_is_flagged() {
        assert_eq!(
            destructive_hits("ALTER TABLE bills RENAME COLUMN a TO b;"),
            vec!["RENAME COLUMN"]
        );
    }

    #[test]
    fn an_additive_migration_is_clean() {
        let sql = "CREATE TABLE t (a INTEGER);\nALTER TABLE t ADD COLUMN b TEXT;";
        assert!(destructive_hits(sql).is_empty());
    }

    #[test]
    fn a_comment_mentioning_drop_is_ignored() {
        let sql = "-- we never DROP TABLE here\nCREATE TABLE t (a INTEGER);";
        assert!(destructive_hits(sql).is_empty());
    }

    #[test]
    fn the_escape_hatch_allows_a_reviewed_drop() {
        let sql = "-- migrations:allow-destructive\nDROP COLUMN legacy;";
        assert!(destructive_hits(sql).is_empty());
    }
}
