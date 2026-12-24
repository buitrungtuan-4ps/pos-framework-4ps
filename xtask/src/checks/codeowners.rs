// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Reports on review ownership: `CODEOWNERS` against `AGENTS.md` §6, and, on request, the default
//! branch's protection ([ADR-0284](../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)
//! decision 4).
//!
//! # It reports; it never edits
//!
//! `AGENTS.md` §8 forbids any tool from changing branch protection, and a fork's settings belong to
//! its owner. So this check reads and prints, and nothing more:
//!
//! - **Offline** (always): every path `AGENTS.md` §6 says needs an owner's review has a
//!   `CODEOWNERS` line that names an owner, by GitHub's last-match-wins rule, and every
//!   `CODEOWNERS` line names at least one well-formed owner. These are findings, and fail the check.
//! - **`--github <owner/repo>`** (optional, `--branch <name>`, default `main`): one read-only
//!   `gh api --method GET repos/<owner/repo>/branches/<branch>/protection`, and a report of whether
//!   code-owner review, linear history, required status checks, admin enforcement and the
//!   force-push refusal are on. These are printed, never findings: what a repository's protection
//!   should be is its owner's decision, and an unreadable setting (no `gh`, no access) is reported
//!   as such rather than guessed.

use std::path::Path;
use std::process::Command;

use super::{Error, repo_root};
use crate::Finding;

const CODEOWNERS: &str = "CODEOWNERS";
const AGENTS: &str = "AGENTS.md";
/// The sentence in `AGENTS.md` §6 that lists the paths needing an owner's review, by its ending.
const OWNER_REVIEW_MARKER: &str = "require an owner review";
const RULE: &str = "codeowners";

/// Runs the offline check, and the GitHub report when `--github` is given.
pub fn run(args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let agents = std::fs::read_to_string(root.join(AGENTS))?;
    let owners = read_codeowners(&root);
    let findings = check(&agents, &owners);
    if let Some(repository) = flag(args, "--github") {
        let branch = flag(args, "--branch").unwrap_or_else(|| "main".to_owned());
        for line in github_report(&repository, &branch) {
            println!("{line}");
        }
    }
    Ok(findings)
}

/// `CODEOWNERS` from the root, `.github/` or `docs/`, the places GitHub reads it from, as
/// `(path, contents)`; empty when there is none, which the check then reports.
fn read_codeowners(root: &Path) -> (String, String) {
    for candidate in [CODEOWNERS, ".github/CODEOWNERS", "docs/CODEOWNERS"] {
        if let Ok(text) = std::fs::read_to_string(root.join(candidate)) {
            return (candidate.to_owned(), text);
        }
    }
    (CODEOWNERS.to_owned(), String::new())
}

/// The value after `name` in `args`.
fn flag(args: &[String], name: &str) -> Option<String> {
    let mut iter = args.iter();
    while let Some(argument) = iter.next() {
        if argument == name {
            return iter.next().cloned();
        }
    }
    None
}

/// The offline findings for `agents` (the text of `AGENTS.md`) against `codeowners`
/// (`(path, contents)`).
fn check(agents: &str, (file, text): &(String, String)) -> Vec<Finding> {
    let rules = parse(text);
    let mut findings = owner_findings(file, &rules);
    let Some(required) = required_paths(agents) else {
        findings.push(
            Finding::new(
                AGENTS,
                RULE,
                format!("could not find the §6 line ending `{OWNER_REVIEW_MARKER}`"),
            )
            .with_hint("keep the sentence that lists the paths needing an owner's review"),
        );
        return findings;
    };
    for path in required {
        match rules
            .iter()
            .rev()
            .find(|rule| matches(&rule.pattern, &path))
        {
            None => findings.push(
                Finding::new(
                    file.clone(),
                    RULE,
                    format!(
                        "`{path}` needs an owner's review (AGENTS.md §6), and no line covers it"
                    ),
                )
                .with_hint(format!("add `/{path} @<owners>`")),
            ),
            Some(rule) if rule.owners.is_empty() => findings.push(
                Finding::new(
                    file.clone(),
                    RULE,
                    format!(
                        "`{path}` needs an owner's review (AGENTS.md §6), and its last matching \
                         line `{}` names no owner",
                        rule.pattern
                    ),
                )
                .at_line(rule.line),
            ),
            Some(_) => {}
        }
    }
    findings
}

/// A finding for every line that names no owner, or an owner GitHub cannot read.
fn owner_findings(file: &str, rules: &[OwnerRule]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for rule in rules {
        if rule.owners.is_empty() {
            findings.push(
                Finding::new(file, RULE, format!("`{}` names no owner", rule.pattern))
                    .at_line(rule.line)
                    .with_hint(
                        "add the team or person who reviews it, e.g. `@maintainers-architecture`",
                    ),
            );
        }
        for owner in rule.owners.iter().filter(|owner| !is_owner(owner)) {
            findings.push(
                Finding::new(
                    file,
                    RULE,
                    format!(
                        "`{owner}` on `{}` is not an owner GitHub can read",
                        rule.pattern
                    ),
                )
                .at_line(rule.line)
                .with_hint("an owner is `@user`, `@org/team` or an email address"),
            );
        }
    }
    findings
}

/// One `CODEOWNERS` line: its pattern, its owners and its one-based line.
#[derive(Debug, PartialEq, Eq)]
struct OwnerRule {
    pattern: String,
    owners: Vec<String>,
    line: u32,
}

/// The rules in `text`, in file order, skipping blank lines and comments.
fn parse(text: &str) -> Vec<OwnerRule> {
    text.lines()
        .zip(1_u32..)
        .filter_map(|(raw, line)| {
            let content = raw.split_once('#').map_or(raw, |(before, _)| before).trim();
            let mut fields = content.split_whitespace();
            let pattern = fields.next()?.to_owned();
            Some(OwnerRule {
                pattern,
                owners: fields.map(str::to_owned).collect(),
                line,
            })
        })
        .collect()
}

/// Whether `owner` is an `@user`, an `@org/team` or an email address.
fn is_owner(owner: &str) -> bool {
    let name_ok = |name: &str| {
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if let Some(handle) = owner.strip_prefix('@') {
        return match handle.split_once('/') {
            Some((org, team)) => name_ok(org) && name_ok(team),
            None => name_ok(handle),
        };
    }
    owner
        .split_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'))
}

/// The repository paths the `AGENTS.md` §6 sentence lists, as directories relative to the root:
/// a bare crate name becomes `crates/<name>/`, a path keeps its own spelling.
fn required_paths(agents: &str) -> Option<Vec<String>> {
    let line = agents
        .lines()
        .find(|line| line.contains(OWNER_REVIEW_MARKER))?;
    let paths: Vec<String> = line
        .split('`')
        .skip(1)
        .step_by(2)
        .map(|name| {
            if name.contains('/') {
                let trimmed = name.trim_start_matches('/');
                if trimmed.ends_with('/') {
                    trimmed.to_owned()
                } else {
                    format!("{trimmed}/")
                }
            } else {
                format!("crates/{name}/")
            }
        })
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// Whether a `CODEOWNERS` `pattern` covers the directory `path` (relative, ending `/`), by
/// GitHub's gitignore-style rules: a leading `/` (or any inner `/`) anchors to the root, a trailing
/// `/` is a directory, `*` matches within one segment and `**` across segments, and a pattern with
/// no inner `/` matches at any depth.
fn matches(pattern: &str, path: &str) -> bool {
    if matches!(pattern, "*" | "**" | "/") {
        return true;
    }
    let anchored = pattern.starts_with('/') || pattern.trim_end_matches('/').contains('/');
    let body = pattern.trim_start_matches('/');
    let body = body.strip_suffix("/**").unwrap_or(body);
    let pattern_segments: Vec<&str> = body.trim_end_matches('/').split('/').collect();
    let segments: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    if anchored {
        prefix_matches(&pattern_segments, &segments)
    } else {
        (0..segments.len()).any(|start| {
            segments
                .get(start..)
                .is_some_and(|rest| prefix_matches(&pattern_segments, rest))
        })
    }
}

/// Whether `pattern` matches a leading run of `segments`, so a directory pattern covers every
/// path beneath it.
fn prefix_matches(pattern: &[&str], segments: &[&str]) -> bool {
    match pattern.split_first() {
        None => true,
        Some((&"**", rest)) => (0..=segments.len()).any(|skip| {
            segments
                .get(skip..)
                .is_some_and(|tail| prefix_matches(rest, tail))
        }),
        Some((first, rest)) => segments
            .split_first()
            .is_some_and(|(segment, others)| glob(first, segment) && prefix_matches(rest, others)),
    }
}

/// `*` and `?` within one path segment.
fn glob(pattern: &str, text: &str) -> bool {
    match pattern.chars().next() {
        None => text.is_empty(),
        Some('*') => {
            let rest = &pattern[1..];
            text.char_indices()
                .map(|(at, _)| at)
                .chain(core::iter::once(text.len()))
                .any(|at| glob(rest, &text[at..]))
        }
        Some(first) => text.chars().next().is_some_and(|head| {
            (first == '?' || first == head)
                && glob(&pattern[first.len_utf8()..], &text[head.len_utf8()..])
        }),
    }
}

/// The branch-protection report: one line per setting, read with one `GET` through `gh`.
fn github_report(repository: &str, branch: &str) -> Vec<String> {
    let endpoint = format!("repos/{repository}/branches/{branch}/protection");
    let mut report = vec![format!(
        "report: branch protection of {repository}@{branch} (read-only; this tool never edits it)"
    )];
    let body = match Command::new("gh")
        .args(["api", "--method", "GET", &endpoint])
        .output()
    {
        Ok(output) if output.status.success() => output.stdout,
        Ok(output) => {
            report.push(format!(
                "report: could not read it: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
            return report;
        }
        Err(error) => {
            report.push(format!("report: could not run `gh`: {error}"));
            return report;
        }
    };
    match serde_json::from_slice::<serde_json::Value>(&body) {
        Ok(protection) => report.extend(describe(&protection)),
        Err(error) => report.push(format!("report: the answer is not JSON: {error}")),
    }
    report
}

/// What a protection document says, one `report:` line per setting this repository relies on.
fn describe(protection: &serde_json::Value) -> Vec<String> {
    let enabled = |pointer: &str| {
        protection
            .pointer(pointer)
            .and_then(serde_json::Value::as_bool)
    };
    let count = |pointer: &str| {
        protection
            .pointer(pointer)
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len)
    };
    let word = |value: Option<bool>| match value {
        Some(true) => "on",
        Some(false) => "OFF",
        None => "not set",
    };
    let approvals = protection
        .pointer("/required_pull_request_reviews/required_approving_review_count")
        .and_then(serde_json::Value::as_u64)
        .map_or_else(|| "not set".to_owned(), |approvals| approvals.to_string());
    vec![
        format!(
            "report: code-owner review required: {}",
            word(enabled(
                "/required_pull_request_reviews/require_code_owner_reviews"
            ))
        ),
        format!("report: approving reviews required: {approvals}"),
        format!(
            "report: linear history: {}",
            word(enabled("/required_linear_history/enabled"))
        ),
        format!(
            "report: required status checks: {}",
            count("/required_status_checks/contexts") + count("/required_status_checks/checks")
        ),
        format!(
            "report: enforced for admins: {}",
            word(enabled("/enforce_admins/enabled"))
        ),
        format!(
            "report: force pushes refused: {}",
            word(enabled("/allow_force_pushes/enabled").map(|allowed| !allowed))
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{check, describe, glob, matches, parse, required_paths};

    const AGENTS: &str =
        "- `pos-core`, `pos-ports`, `pos-proto`, and `.github/` require an owner review.\n";

    fn owners(text: &str) -> (String, String) {
        ("CODEOWNERS".to_owned(), text.to_owned())
    }

    #[test]
    fn the_agents_sentence_names_four_paths() {
        assert_eq!(
            required_paths(AGENTS),
            Some(vec![
                "crates/pos-core/".to_owned(),
                "crates/pos-ports/".to_owned(),
                "crates/pos-proto/".to_owned(),
                ".github/".to_owned(),
            ])
        );
        assert_eq!(required_paths("nothing here"), None);
    }

    #[test]
    fn patterns_follow_github_s_rules() {
        assert!(matches("/crates/pos-core/", "crates/pos-core/"));
        assert!(matches("/crates/", "crates/pos-core/"));
        assert!(matches("*", "crates/pos-core/"));
        assert!(matches("/crates/pos-*/", "crates/pos-core/"));
        assert!(matches("crates/**", "crates/pos-core/"));
        assert!(matches(".github/", ".github/"));
        assert!(
            matches("pos-core/", "crates/pos-core/"),
            "unanchored matches at any depth"
        );
        assert!(
            !matches("/pos-core/", "crates/pos-core/"),
            "anchored to the root"
        );
        assert!(!matches("/crates/pos-core-x/", "crates/pos-core/"));
        assert!(!matches("/crates/pos-cloud-api/", "crates/pos-core/"));
        assert!(glob("p?s-*e", "pos-core"));
        assert!(!glob("pos-*x", "pos-core"));
    }

    #[test]
    fn a_covered_tree_has_no_finding() {
        let text = "# routing\n/crates/pos-core/ @maintainers-domain\n/crates/pos-ports/ @a\n\
                    /crates/pos-proto/ @org/team\n/.github/ owner@example.com\n";
        assert!(check(AGENTS, &owners(text)).is_empty());
    }

    #[test]
    fn a_missing_path_and_an_ownerless_line_are_findings() {
        let text = "/crates/pos-core/ @maintainers-domain\n/crates/pos-ports/\n/.github/ @x\n";
        let findings = check(AGENTS, &owners(text));
        let messages: Vec<&str> = findings.iter().map(|f| f.message.as_str()).collect();
        assert!(
            messages
                .iter()
                .any(|m| m.contains("`/crates/pos-ports/` names no owner"))
        );
        assert!(
            messages
                .iter()
                .any(|m| m.contains("`crates/pos-ports/` needs an owner's review"))
        );
        assert!(
            messages
                .iter()
                .any(|m| m.contains("`crates/pos-proto/` needs an owner's review"))
        );
        assert_eq!(findings.len(), 3, "{messages:?}");
    }

    #[test]
    fn the_last_matching_line_wins() {
        // A later line with no owner un-owns what an earlier line owned, as on GitHub.
        let text = "/crates/ @a\n/.github/ @a\n/crates/pos-proto/\n";
        let findings = check(AGENTS, &owners(text));
        assert!(
            findings
                .iter()
                .any(|f| f.message.contains("`crates/pos-proto/` needs") && f.line == Some(3)),
            "{findings:?}"
        );
    }

    #[test]
    fn a_malformed_owner_is_a_finding() {
        let text = "/crates/ @a\n/.github/ maintainers\n";
        let findings = check(AGENTS, &owners(text));
        assert!(findings.iter().any(|f| f.message.contains("`maintainers`")));
    }

    #[test]
    fn a_missing_codeowners_reports_every_path() {
        assert_eq!(check(AGENTS, &owners("")).len(), 4);
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let rules = parse("# a comment\n\n/docs/ @a # trailing\n");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].owners, ["@a"]);
        assert_eq!(rules[0].line, 3);
    }

    #[test]
    fn the_report_words_each_setting() {
        let protection = serde_json::json!({
            "required_pull_request_reviews": {
                "require_code_owner_reviews": true,
                "required_approving_review_count": 1
            },
            "required_linear_history": { "enabled": true },
            "required_status_checks": { "contexts": ["ci"], "checks": [] },
            "enforce_admins": { "enabled": false },
            "allow_force_pushes": { "enabled": false }
        });
        let report = describe(&protection);
        for line in [
            "report: code-owner review required: on",
            "report: approving reviews required: 1",
            "report: linear history: on",
            "report: required status checks: 1",
            "report: enforced for admins: OFF",
            "report: force pushes refused: on",
        ] {
            assert!(report.contains(&line.to_owned()), "{line} in {report:?}");
        }
        let empty = describe(&serde_json::json!({}));
        assert!(empty.contains(&"report: linear history: not set".to_owned()));
    }
}
