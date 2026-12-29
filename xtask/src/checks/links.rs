// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Internal documentation links must resolve.
//!
//! Documentation rots silently, and a specification whose cross-references are
//! broken is worse than one with none: a reader who follows a dead link concludes
//! the rule does not exist. Only repository-relative links are checked — no
//! network, so this stays in the fast pull-request job.
//!
//! A document nobody links is as lost as a dead link: every one under `docs/` must be linked from
//! `docs/README.md` or from the `README.md` of its own directory.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{Error, repo_root};
use crate::Finding;

/// Checks every markdown file outside the frozen archive and `target/`.
pub fn run(_args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let mut findings = Vec::new();

    for path in markdown_files(&root)? {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let text = std::fs::read_to_string(&path)?;
        let dir = path.parent().unwrap_or(&root);

        for (index, line) in text.lines().enumerate() {
            let line_number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            for target in link_targets(line) {
                if target.starts_with("http://")
                    || target.starts_with("https://")
                    || target.starts_with("mailto:")
                {
                    continue;
                }
                // A bare `#anchor` points inside this file; heading-slug checking
                // is a separate rule, deliberately not conflated with this one.
                let (file_part, _anchor) = target.split_once('#').unwrap_or((target, ""));
                if file_part.is_empty() {
                    continue;
                }
                let resolved = dir.join(file_part);
                if !resolved.exists() && !replaced_by_the_baseline(&rel, file_part) {
                    findings.push(
                        Finding::new(&rel, "links", format!("`{target}` does not exist"))
                            .at_line(line_number),
                    );
                }
            }
        }
    }
    findings.extend(unlisted(&root)?);
    Ok(findings)
}

/// The index of every document.
const INDEX: &str = "docs/README.md";

/// The documents under `docs/` no index links. The decision records have an index and a check of
/// their own (`xtask gen-docs`), and the archive is frozen.
fn unlisted(root: &Path) -> Result<Vec<Finding>, Error> {
    let docs = root.join("docs");
    let mut listed = BTreeSet::new();
    let mut documents = Vec::new();
    for path in markdown_files(&docs)? {
        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        if rel.starts_with("docs/adr") || rel.starts_with(ARCHIVE) {
            continue;
        }
        if rel.file_name().is_some_and(|name| name == "README.md") {
            let dir = rel.parent().unwrap_or(&rel).to_path_buf();
            let text = std::fs::read_to_string(&path)?;
            listed.extend(listed_by(&dir, &text));
        }
        documents.push(rel);
    }
    Ok(missing(&documents, &listed))
}

/// The files an index in `dir` links, in `dir` and below.
fn listed_by(dir: &Path, text: &str) -> BTreeSet<PathBuf> {
    text.lines()
        .flat_map(link_targets)
        .filter_map(|target| target.split('#').next())
        .filter(|target| !target.is_empty() && !target.starts_with(".."))
        .map(|target| dir.join(target))
        .collect()
}

/// A finding for each document that is not listed; [`INDEX`] itself is the start.
fn missing(documents: &[PathBuf], listed: &BTreeSet<PathBuf>) -> Vec<Finding> {
    documents
        .iter()
        .filter(|document| !document.ends_with(INDEX) && !listed.contains(*document))
        .map(|document| {
            Finding::new(
                document.display().to_string(),
                "links",
                "is in no index of documents",
            )
            .with_hint(format!("add a row for it to {INDEX}"))
        })
        .collect()
}

/// Whether a decision record names one of the numbered schema files the baselines replaced. A merged record
/// is not edited, and names the file at the tag `schema-replay-final` (ADR-0350 decision 10).
fn replaced_by_the_baseline(document: &str, target: &str) -> bool {
    document.starts_with("docs/adr/")
        && ["store-postgres/migrations/0", "store-sqlite/migrations/0"]
            .iter()
            .any(|files| target.contains(files))
}

/// Extracts every `](target)` from a line of markdown.
fn link_targets(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b']' && bytes[i + 1] == b'(' {
            let start = i + 2;
            if let Some(len) = line[start..].find(')') {
                let target = line[start..start + len].trim();
                // Skip inline titles: `](path "Title")`.
                let target = target.split_whitespace().next().unwrap_or(target);
                if !target.is_empty() {
                    out.push(target);
                }
                i = start + len;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The frozen Vietnamese design archive (ADR-0170 decision 1), whose links are not checked.
const ARCHIVE: &str = "docs/archive/vi";

fn markdown_files(root: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    let skip: BTreeSet<&str> = ["target", ".git", "vendor", "node_modules"]
        .into_iter()
        .collect();
    // The Vietnamese archive is frozen and unmaintained by design, so its internal
    // links are not this check's business.
    let archive = root.join(ARCHIVE);
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if !skip.contains(name) && path != archive {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "md") {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{listed_by, missing};

    #[test]
    fn a_document_no_index_links_is_a_finding() {
        let mut listed = listed_by(
            Path::new("docs"),
            "| [a](guides/a.md#top) | [isms](isms/README.md) | [out](../README.md) |\n",
        );
        listed.extend(listed_by(Path::new("docs/isms"), "- [one](01-one.md)\n"));
        let documents = [
            "docs/README.md",
            "docs/guides/a.md",
            "docs/isms/README.md",
            "docs/isms/01-one.md",
            "docs/metrics/b.md",
        ]
        .map(PathBuf::from);
        let files: Vec<String> = missing(&documents, &listed)
            .into_iter()
            .map(|finding| finding.file)
            .collect();
        assert_eq!(files, ["docs/metrics/b.md"]);
    }
}
