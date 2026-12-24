//! `cargo xtask sbom [--out <path>]`: a CycloneDX 1.5 software bill of materials for the Rust
//! workspace, for a release to ship beside its artifacts (ISO plan B2, A.8.28).
//!
//! It lists every package `cargo metadata --locked` resolves for the workspace: the workspace's own
//! crates as applications and every dependency as a library, each with its version, its `pkg:cargo`
//! package URL and its declared licence. The document is deterministic for a given lockfile
//! (components sorted, no timestamp, no random serial), so two runs on one tag produce the same
//! bytes and a release's `SHA256SUMS` can cover it.
//!
//! Without `--out` it prints to standard output. The document is named for `POS_EDGE_RELEASE_VERSION`,
//! the variable the release build stamps the binary with, when it is set.

use std::collections::BTreeMap;
use std::process::Command;

use serde_json::{Value, json};

use crate::Finding;
use crate::checks::{Error, repo_root};

/// One component of the bill.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Component {
    /// The crate's name.
    pub name: String,
    /// Its exact version.
    pub version: String,
    /// Its SPDX licence expression, when the manifest declares one.
    pub license: Option<String>,
    /// Whether it is one of the workspace's own crates.
    pub own: bool,
}

/// The components `cargo metadata` output describes, sorted by name and version.
///
/// # Errors
///
/// When the output is not cargo's metadata format.
pub fn components(metadata: &Value) -> Result<Vec<Component>, Error> {
    let members: Vec<&str> = metadata["workspace_members"]
        .as_array()
        .ok_or("cargo metadata has no workspace_members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?;
    let mut found: BTreeMap<(String, String), Component> = BTreeMap::new();
    for package in packages {
        let name = package["name"].as_str().unwrap_or_default().to_owned();
        let version = package["version"].as_str().unwrap_or_default().to_owned();
        let id = package["id"].as_str().unwrap_or_default();
        let component = Component {
            name: name.clone(),
            version: version.clone(),
            license: package["license"].as_str().map(str::to_owned),
            own: members.contains(&id),
        };
        found.insert((name, version), component);
    }
    Ok(found.into_values().collect())
}

/// The CycloneDX document for `components`, named for the workspace `version`.
#[must_use]
pub fn document(components: &[Component], version: &str) -> Value {
    let entries: Vec<Value> = components
        .iter()
        .map(|component| {
            let purl = format!("pkg:cargo/{}@{}", component.name, component.version);
            let mut entry = json!({
                "type": if component.own { "application" } else { "library" },
                "bom-ref": purl,
                "name": component.name,
                "version": component.version,
                "purl": purl,
            });
            if let Some(license) = &component.license {
                entry["licenses"] = json!([{ "expression": license }]);
            }
            entry
        })
        .collect();
    json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": { "type": "application", "name": "pos", "version": version },
            "tools": [{ "name": "cargo xtask sbom" }],
        },
        "components": entries,
    })
}

/// Runs the command.
///
/// # Errors
///
/// When `cargo metadata` fails or the output cannot be written.
pub fn run(args: &[String]) -> Result<Vec<Finding>, Error> {
    let out = match args {
        [] => None,
        [flag, path] if flag == "--out" => Some(path.clone()),
        _ => return Err("usage: cargo xtask sbom [--out <path>]".into()),
    };
    let root = repo_root();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(&root)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    // The release's version, as the release build reads it; else the workspace's, if it names one.
    let version = match std::env::var("POS_EDGE_RELEASE_VERSION") {
        Ok(release) if !release.is_empty() => release,
        _ => workspace_version(&std::fs::read_to_string(root.join("Cargo.toml"))?),
    };
    let text = serde_json::to_string_pretty(&document(&components(&metadata)?, &version))?;
    match out {
        Some(path) => std::fs::write(path, text + "\n")?,
        None => println!("{text}"),
    }
    Ok(Vec::new())
}

/// `[workspace.package] version` from the root manifest, or `0.0.0` when it names none.
fn workspace_version(manifest: &str) -> String {
    manifest
        .parse::<toml::Table>()
        .ok()
        .and_then(|table| {
            table
                .get("workspace")?
                .get("package")?
                .get("version")?
                .as_str()
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "0.0.0".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{components, document, workspace_version};
    use serde_json::json;

    fn metadata() -> serde_json::Value {
        json!({
            "workspace_members": ["path+file:///r/crates/pos-core#0.1.0"],
            "packages": [
                { "name": "serde", "version": "1.0.200", "id": "registry+serde@1.0.200", "license": "MIT OR Apache-2.0" },
                { "name": "pos-core", "version": "0.1.0", "id": "path+file:///r/crates/pos-core#0.1.0", "license": null },
            ],
        })
    }

    #[test]
    fn the_workspace_is_the_application_and_dependencies_are_libraries() {
        let found = components(&metadata()).expect("parses");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "pos-core");
        assert!(found[0].own);
        assert!(!found[1].own);
    }

    #[test]
    fn the_document_is_cyclonedx_with_package_urls_and_licences() {
        let doc = document(&components(&metadata()).expect("parses"), "0.14.1");
        assert_eq!(doc["bomFormat"], "CycloneDX");
        assert_eq!(doc["specVersion"], "1.5");
        assert_eq!(doc["metadata"]["component"]["version"], "0.14.1");
        assert_eq!(doc["components"][1]["purl"], "pkg:cargo/serde@1.0.200");
        assert_eq!(
            doc["components"][1]["licenses"][0]["expression"],
            "MIT OR Apache-2.0"
        );
        assert_eq!(doc["components"][0]["type"], "application");
        assert!(doc["components"][0].get("licenses").is_none());
    }

    #[test]
    fn the_version_comes_from_the_workspace_manifest() {
        assert_eq!(
            workspace_version("[workspace.package]\nversion = \"1.2.3\"\n"),
            "1.2.3"
        );
        assert_eq!(workspace_version("[workspace]\n"), "0.0.0");
    }
}
