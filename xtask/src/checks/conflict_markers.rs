// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The conflict-marker gate: no tracked source or document file holds a line a merge left behind.
//!
//! Git marks an unresolved conflict with three kinds of line: one starting `<<<<<<< `, one that is
//! exactly `=======`, and one starting `>>>>>>> `. A file that keeps them still commits, and most
//! of the formats here still parse with them (a Markdown file renders them as text and a heading),
//! so nothing else fails. Markers reached `main` in `docs/adr/README.md` through four merges that
//! way before this gate existed.
//!
//! # Scope
//!
//! The tracked files with the extensions in [`EXTENSIONS`], outside `vendor/`, which is copied in
//! as it was published and is not this repository's to edit (AGENTS.md §2). A Markdown setext
//! heading underlined with exactly seven `=` is indistinguishable from a marker and is reported;
//! underline it with another length, or use an `#` heading.

use std::path::Path;

use super::{Error, repo_root};
use crate::Finding;

/// The file extensions scanned.
const EXTENSIONS: [&str; 8] = ["rs", "md", "ts", "tsx", "json", "toml", "sql", "yml"];

/// The directory that is not scanned: third-party code, kept as published.
const EXCLUDED: &str = "vendor/";

/// The one-based lines of `contents` that are conflict markers.
///
/// Pure: no filesystem. A trailing carriage return is ignored, so a file with Windows line endings
/// is read the same way.
#[must_use]
pub fn scan(contents: &str) -> Vec<u32> {
    contents
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            line.starts_with("<<<<<<< ") || line.starts_with(">>>>>>> ") || line == "======="
        })
        .map(|(index, _)| u32::try_from(index + 1).unwrap_or(u32::MAX))
        .collect()
}

/// Whether the gate reads `path`: a scanned extension, outside [`EXCLUDED`].
#[must_use]
pub fn in_scope(path: &str) -> bool {
    !path.starts_with(EXCLUDED)
        && Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| EXTENSIONS.contains(&ext))
}

/// Evaluates the gate against already-read files: `(repository-relative path, contents)`.
///
/// Pure, so it can be tested against literal fixtures. Files out of scope are skipped.
#[must_use]
pub fn check(files: &[(String, String)]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (path, contents) in files.iter().filter(|(path, _)| in_scope(path)) {
        for line in scan(contents) {
            findings.push(
                Finding::new(
                    path,
                    "conflict-markers",
                    "a merge conflict marker is still here",
                )
                .at_line(line)
                .with_hint(
                    "resolve the conflict: keep the text that is right, and delete the \
                         `<<<<<<<`, `=======` and `>>>>>>>` lines",
                ),
            );
        }
    }
    findings.sort_by(|a, b| (&a.file, &a.line).cmp(&(&b.file, &b.line)));
    findings
}

/// Reads the tracked files in scope and evaluates the gate.
pub fn run(_args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let output = std::process::Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(&root)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let mut files = Vec::new();
    for path in output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        let path = String::from_utf8_lossy(path).into_owned();
        if !in_scope(&path) {
            continue;
        }
        // A tracked file deleted in the working tree has nothing to scan.
        let Ok(bytes) = std::fs::read(root.join(&path)) else {
            continue;
        };
        files.push((path, String::from_utf8_lossy(&bytes).into_owned()));
    }
    Ok(check(&files))
}

// ---------------------------------------------------------------------------
// Tests. A check nobody has watched fail is not a check. The markers are built with `concat!`
// so this file holds none of its own.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::{check, in_scope, scan};

    const OURS: &str = concat!("<<<<<<", "< HEAD");
    const MIDDLE: &str = concat!("======", "=");
    const THEIRS: &str = concat!(">>>>>>", "> origin/main");

    #[test]
    fn a_whole_conflict_is_reported_on_each_of_its_three_lines() {
        let text = format!("intro\n{OURS}\nmine\n{MIDDLE}\ntheirs\n{THEIRS}\nend\n");
        assert_eq!(scan(&text), vec![2, 4, 6]);
    }

    #[test]
    fn a_marker_with_windows_line_endings_is_reported() {
        let text = format!("a\r\n{MIDDLE}\r\nb\r\n");
        assert_eq!(scan(&text), vec![2]);
    }

    #[test]
    fn a_setext_underline_of_another_length_and_an_indented_marker_pass() {
        let text =
            format!("Title\n{MIDDLE}=\n\nOther\n======\n  {OURS}\n// {THEIRS}\n{MIDDLE} x\n");
        assert!(scan(&text).is_empty(), "{:?}", scan(&text));
    }

    #[test]
    fn seven_angle_brackets_without_the_space_pass() {
        let text = concat!("<<<<<<", "<\n", ">>>>>>", ">\n");
        assert!(scan(text).is_empty());
    }

    #[test]
    fn only_the_listed_extensions_outside_vendor_are_in_scope() {
        for path in [
            "docs/adr/README.md",
            "crates/pos-core/src/lib.rs",
            "ui/src/App.tsx",
            "ui/src/main.ts",
            "docs/openapi.json",
            "Cargo.toml",
            "crates/adapters/store-postgres/migrations/0001_init.sql",
            ".github/workflows/pr.yml",
        ] {
            assert!(in_scope(path), "{path} should be scanned");
        }
        for path in [
            "vendor/some-crate/src/lib.rs",
            "deploy/bootstrap.sh",
            "Cargo.lock",
            "README",
            "deploy/compose.yaml",
        ] {
            assert!(!in_scope(path), "{path} should not be scanned");
        }
    }

    #[test]
    fn check_names_the_file_and_line_and_skips_files_out_of_scope() {
        let marked = format!("ok\n{OURS}\n");
        let files = vec![
            ("docs/adr/README.md".to_owned(), marked.clone()),
            ("vendor/x/README.md".to_owned(), marked.clone()),
            ("deploy/run.sh".to_owned(), marked),
            ("docs/clean.md".to_owned(), "fine\n".to_owned()),
        ];
        let findings = check(&files);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].file, "docs/adr/README.md");
        assert_eq!(findings[0].line, Some(2));
        assert_eq!(findings[0].rule, "conflict-markers");
    }
}
