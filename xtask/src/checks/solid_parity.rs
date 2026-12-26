// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Every front end resolves one and the same `solid-js`
//! ([ADR-0320](../../../docs/adr/0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)
//! decision 5, step 1.7 of the UI standard).
//!
//! The till and the console are separate pnpm packages with separate lockfiles, and the code they
//! share in `packages/` (the package renderer, later the kit) has no `node_modules` of its own: each
//! front end builds it against its own `solid-js` (`resolve.dedupe`). Two versions would mean the
//! renderer the console previews with is not the one the till draws with, and the deferred move to
//! Solid 2 has to land in both at once. So each lockfile, `ui/pnpm-lock.yaml`,
//! `dashboard/pnpm-lock.yaml` and any `packages/*/pnpm-lock.yaml`, must resolve exactly one
//! `solid-js`, and all of them the same one.

use std::collections::{BTreeMap, BTreeSet};

use super::{Error, repo_root};
use crate::Finding;

const RULE: &str = "solid-parity";

/// The front ends' lockfiles, always checked.
pub const LOCKFILES: &[&str] = &["dashboard/pnpm-lock.yaml", "ui/pnpm-lock.yaml"];

/// The `solid-js` versions a pnpm lockfile resolves: each `solid-js@<version>:` key of its
/// `packages:` and `snapshots:` sections, peer suffixes ignored.
#[must_use]
pub fn resolved(lockfile: &str) -> BTreeSet<String> {
    lockfile
        .lines()
        .filter_map(|line| {
            let key = line.strip_prefix("  ")?.trim_end().strip_suffix(':')?;
            let key = key.trim_matches('\'');
            let version = key.strip_prefix("solid-js@")?;
            let version = version.split('(').next().unwrap_or(version);
            (!version.is_empty()).then(|| version.to_owned())
        })
        .collect()
}

/// The findings for the lockfiles and the versions each resolves.
#[must_use]
pub fn compare(versions: &BTreeMap<String, BTreeSet<String>>) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (file, found) in versions {
        match found.len() {
            0 => findings.push(Finding::new(file, RULE, "resolves no solid-js")),
            1 => {}
            _ => findings.push(Finding::new(
                file,
                RULE,
                format!(
                    "resolves {} versions of solid-js ({}); a front end has one",
                    found.len(),
                    found.iter().cloned().collect::<Vec<_>>().join(", ")
                ),
            )),
        }
    }
    let all: BTreeSet<&String> = versions.values().flatten().collect();
    if all.len() > 1 {
        let each: Vec<String> = versions
            .iter()
            .map(|(file, found)| {
                let found: Vec<&str> = found.iter().map(String::as_str).collect();
                format!("{file} {}", found.join("/"))
            })
            .collect();
        findings.push(
            Finding::new(
                LOCKFILES[0],
                RULE,
                format!(
                    "the front ends resolve different solid-js: {}",
                    each.join(", ")
                ),
            )
            .with_hint("upgrade solid-js in every front end in the same pull request"),
        );
    }
    findings
}

/// Reads each lockfile and holds them to one `solid-js`.
///
/// # Errors
///
/// A front end's lockfile cannot be read.
pub fn run(_args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let mut files: Vec<String> = LOCKFILES.iter().map(|file| (*file).to_owned()).collect();
    if let Ok(packages) = std::fs::read_dir(root.join("packages")) {
        for entry in packages.flatten() {
            if entry.path().join("pnpm-lock.yaml").is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                files.push(format!("packages/{name}/pnpm-lock.yaml"));
            }
        }
    }
    let mut versions = BTreeMap::new();
    for file in files {
        let text = std::fs::read_to_string(root.join(&file))
            .map_err(|error| format!("{file}: {error}"))?;
        versions.insert(file, resolved(&text));
    }
    Ok(compare(&versions))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::{compare, resolved};

    const LOCK: &str = "\
importers:
  .:
    dependencies:
      solid-js:
        specifier: ^1.9.17
        version: 1.9.17
packages:
  '@solidjs/router@1.0.0':
    peerDependencies:
      solid-js: ^1.8.6
  solid-js@1.9.17:
    resolution: {integrity: sha512-x}
snapshots:
  '@solidjs/router@1.0.0(solid-js@1.9.17)':
    dependencies:
      solid-js: 1.9.17
  solid-js@1.9.17:
    dependencies:
      csstype: 3.1.3
";

    fn set(versions: &[&str]) -> BTreeSet<String> {
        versions
            .iter()
            .map(|version| (*version).to_owned())
            .collect()
    }

    #[test]
    fn reads_the_resolved_version_and_nothing_else() {
        assert_eq!(resolved(LOCK), set(&["1.9.17"]));
        assert_eq!(
            resolved("packages:\n  'solid-js@2.0.0(x@1)':\n"),
            set(&["2.0.0"])
        );
        assert!(resolved("packages:\n  solid-refresh@0.6.3:\n").is_empty());
    }

    #[test]
    fn the_front_ends_must_agree_on_one_version() {
        let same = BTreeMap::from([
            ("dashboard/pnpm-lock.yaml".to_owned(), set(&["1.9.17"])),
            ("ui/pnpm-lock.yaml".to_owned(), set(&["1.9.17"])),
        ]);
        assert!(compare(&same).is_empty());
        let apart = BTreeMap::from([
            ("dashboard/pnpm-lock.yaml".to_owned(), set(&["1.9.17"])),
            ("ui/pnpm-lock.yaml".to_owned(), set(&["2.0.0"])),
        ]);
        let found = compare(&apart);
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("2.0.0") && found[0].message.contains("1.9.17"));
        let two = BTreeMap::from([("ui/pnpm-lock.yaml".to_owned(), set(&["1.9.16", "1.9.17"]))]);
        assert!(
            compare(&two)
                .iter()
                .any(|f| f.message.contains("2 versions"))
        );
        let none = BTreeMap::from([("ui/pnpm-lock.yaml".to_owned(), set(&[]))]);
        assert_eq!(compare(&none).len(), 1);
    }
}
