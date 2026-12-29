// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The front ends name tokens rather than write values
//! ([ADR-0320](../../../docs/adr/0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)
//! decision 9, step 1.5 of the UI standard).
//!
//! A value in the till's or the console's code should be a token from `packages/shared/styles/`
//! (ADR-0320 decision 4). This check counts, per file under `ui/src` and `dashboard/src`, the
//! places that write one instead (see [`scan::Kind`]): a Tailwind arbitrary value, a numeric
//! `z-*`, a colour by value or from Tailwind's stock palette, a length with a unit, and an inline
//! `style=`. The token files themselves are outside both trees, and generated types are skipped.
//!
//! `tools/token-lint-baseline.toml` holds today's counts, written by `--write-baseline` and never
//! by hand. A count above its file's baseline fails: name a token. A count below it fails too, until
//! `--write-baseline` lowers it, so the baseline follows every value that moves to a token. As with
//! `hand-types`, `--write-baseline` refuses to raise a front end's total for any kind; it may move
//! counts between files, so a file split in two carries its debt with it rather than blocking.

mod scan;

use std::collections::BTreeMap;
use std::path::Path;

pub use scan::{Hit, Kind, scan_css, scan_script};

use super::{Error, repo_root};
use crate::Finding;

const RULE: &str = "token-lint";

/// The baseline file, from the repository root.
pub const BASELINE: &str = "tools/token-lint-baseline.toml";

/// The trees measured: one per front end, and the kit components promoted out of the till's
/// (ADR-0334), which stay under the kit's rules.
pub const ROOTS: &[&str] = &["dashboard/src", "ui/src", "packages/ui-kit/src"];

/// Counts by kind, for one file.
pub type Counts = BTreeMap<Kind, usize>;

/// Counts by file, repository-relative with `/`.
pub type Table = BTreeMap<String, Counts>;

/// Whether a path under a measured tree is read, and how: `Some(true)` for a stylesheet,
/// `Some(false)` for a script, `None` for a file that is skipped.
fn reader(path: &str) -> Option<bool> {
    if path.contains("/generated/") || path.contains(".test.") || path.ends_with(".d.ts") {
        return None;
    }
    if path.ends_with(".css") {
        Some(true)
    } else if path.ends_with(".tsx") || path.ends_with(".ts") {
        Some(false)
    } else {
        None
    }
}

/// The hits in one file's text.
#[must_use]
pub fn hits(path: &str, text: &str) -> Vec<Hit> {
    match reader(path) {
        Some(true) => scan_css(text),
        Some(false) => scan_script(text),
        None => Vec::new(),
    }
}

/// `hits` counted by kind.
#[must_use]
pub fn count(hits: &[Hit]) -> Counts {
    let mut counts = Counts::new();
    for hit in hits {
        *counts.entry(hit.kind).or_default() += 1;
    }
    counts
}

/// Every file under `dir`, repository-relative.
pub(super) fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), Error> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(root, &path, out)?;
        } else if let Ok(relative) = path.strip_prefix(root) {
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Every measured file with at least one hit, and its hits.
fn measure(root: &Path) -> Result<BTreeMap<String, Vec<Hit>>, Error> {
    let mut files = Vec::new();
    for tree in ROOTS {
        let dir = root.join(tree);
        if dir.is_dir() {
            walk(root, &dir, &mut files)?;
        }
    }
    let mut found = BTreeMap::new();
    for file in files {
        if reader(&file).is_none() {
            continue;
        }
        let text = std::fs::read_to_string(root.join(&file))?;
        let file_hits = hits(&file, &text);
        if !file_hits.is_empty() {
            found.insert(file, file_hits);
        }
    }
    Ok(found)
}

/// The counts a baseline file holds.
///
/// # Errors
///
/// The text is not TOML, or has no `[files]` table of tables of whole numbers by known kind.
pub fn parse_baseline(text: &str) -> Result<Table, Error> {
    let value: toml::Table = text.parse()?;
    let files = value
        .get("files")
        .and_then(toml::Value::as_table)
        .ok_or("no [files] table")?;
    let mut table = Table::new();
    for (file, entry) in files {
        let entry = entry
            .as_table()
            .ok_or_else(|| format!("{file}: not a table of counts"))?;
        let mut counts = Counts::new();
        for (key, value) in entry {
            let kind = Kind::from_key(key).ok_or_else(|| format!("{file}: unknown kind {key}"))?;
            let value = value
                .as_integer()
                .and_then(|value| usize::try_from(value).ok())
                .ok_or_else(|| format!("{file}: {key} is not a whole number"))?;
            counts.insert(kind, value);
        }
        table.insert(file.clone(), counts);
    }
    Ok(table)
}

/// The baseline file for `table`. Zero counts and empty files are left out.
#[must_use]
pub fn render_baseline(table: &Table) -> String {
    let mut text = String::from(
        "# Values the front ends write instead of naming a token from packages/shared/styles, per file\n\
         # (ADR-0320 decision 9). Each count only falls: `cargo xtask token-lint` fails above it, and\n\
         # below it until `cargo xtask token-lint --write-baseline` lowers it. Never edit by hand; the\n\
         # writer refuses to raise a front end's total for any kind.\n\
         \n\
         [files]\n",
    );
    for (file, counts) in table {
        let fields: Vec<String> = Kind::ALL
            .iter()
            .filter_map(|kind| {
                counts
                    .get(kind)
                    .filter(|count| **count > 0)
                    .map(|count| format!("{} = {count}", kind.key()))
            })
            .collect();
        if !fields.is_empty() {
            text.push_str(&format!("\"{file}\" = {{ {} }}\n", fields.join(", ")));
        }
    }
    text
}

/// The front end a repository-relative path belongs to: its first component.
fn front_end(file: &str) -> &str {
    file.split('/').next().unwrap_or(file)
}

/// Each front end's total for each kind.
fn totals(table: &Table) -> BTreeMap<(String, Kind), usize> {
    let mut totals = BTreeMap::new();
    for (file, counts) in table {
        for (kind, count) in counts {
            *totals
                .entry((front_end(file).to_owned(), *kind))
                .or_default() += count;
        }
    }
    totals
}

/// The baseline `found` would write over `current`, or why it may not: no front end's total for a
/// kind may rise. An empty `current` (no baseline yet) takes `found` as it is.
///
/// # Errors
///
/// A front end's total for a kind is above its current baseline.
pub fn lowered(current: &Table, found: &Table) -> Result<Table, String> {
    if current.is_empty() {
        return Ok(found.clone());
    }
    let allowed = totals(current);
    for ((front, kind), total) in totals(found) {
        let limit = allowed.get(&(front.clone(), kind)).copied().unwrap_or(0);
        if total > limit {
            return Err(format!(
                "{front} has {total} {} values, above its baseline total of {limit}; the baseline \
                 only falls, so {}",
                kind.key(),
                kind.remedy()
            ));
        }
    }
    Ok(found.clone())
}

/// The findings for one file whose hits are `hits` while its baseline is `allowed`.
#[must_use]
pub fn compare(file: &str, hits: &[Hit], allowed: Option<&Counts>) -> Vec<Finding> {
    let counts = count(hits);
    let mut findings = Vec::new();
    for kind in Kind::ALL {
        let count = counts.get(&kind).copied().unwrap_or(0);
        let limit = allowed.and_then(|a| a.get(&kind)).copied().unwrap_or(0);
        if count > limit {
            let of_kind: Vec<&Hit> = hits.iter().filter(|hit| hit.kind == kind).collect();
            let listed: Vec<String> = of_kind
                .iter()
                .map(|hit| format!("{}:{}", hit.line, hit.text))
                .collect();
            let line = of_kind.last().map_or(1, |hit| hit.line);
            findings.push(
                Finding::new(
                    file,
                    RULE,
                    format!(
                        "{count} {} values, above the baseline's {limit} ({})",
                        kind.key(),
                        listed.join(", ")
                    ),
                )
                .at_line(line)
                .with_hint(kind.remedy()),
            );
        } else if count < limit {
            findings.push(Finding::new(
                file,
                RULE,
                format!(
                    "{count} {} values, below the baseline's {limit}: run `cargo xtask token-lint \
                     --write-baseline` and commit {BASELINE}",
                    kind.key()
                ),
            ));
        }
    }
    findings
}

/// Counts each file's untokenised values and holds them to the baseline, or with
/// `--write-baseline` writes the baseline from them.
///
/// # Errors
///
/// A measured file or the baseline cannot be read, or `--write-baseline` would raise a total.
pub fn run(args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let found = measure(&root)?;
    let table: Table = found
        .iter()
        .map(|(file, hits)| (file.clone(), count(hits)))
        .collect();
    let baseline_path = root.join(BASELINE);
    let current = match std::fs::read_to_string(&baseline_path) {
        Ok(text) => parse_baseline(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Table::new(),
        Err(error) => return Err(error.into()),
    };
    if args.iter().any(|argument| argument == "--write-baseline") {
        let next = lowered(&current, &table)?;
        std::fs::write(&baseline_path, render_baseline(&next))?;
        let total: usize = next.values().flat_map(BTreeMap::values).sum();
        eprintln!(
            "token-lint: {} file(s), {total} value(s) in {BASELINE}",
            next.len()
        );
        return Ok(Vec::new());
    }
    let mut findings = Vec::new();
    for (file, hits) in &found {
        findings.extend(compare(file, hits, current.get(file)));
    }
    for (file, counts) in &current {
        if !found.contains_key(file) {
            findings.extend(compare(file, &[], Some(counts)));
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests;
