// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Every route declares who may call it
//! ([ADR-0294](../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
//! decision 3).
//!
//! Read from the committed OpenAPI documents, which their own tests hold to the code
//! (ADR-0177): an operation passes when it names
//!
//! - an `x-permission` — a catalogue id, several, or `self` for a console route that acts only on
//!   the caller's own session or account;
//! - a credential role — the `/v1` key scope or the store-box credential scope its `security`
//!   requirement names;
//! - `security: []` with an `x-public-reason`; or
//! - `x-any-signed-in-person` with a one-line reason, for an edge route any signed-in person on a
//!   paired device may call.
//!
//! An operation that names none of these fails, so a route added without a permission is caught in
//! the pull request that adds it. The few that cannot declare one yet are listed in [`EXCEPTIONS`]
//! with the reason, and an exception that no longer matches an undeclared route fails too, so the
//! list only shrinks.
//!
//! Every config node declares one too ([ADR-0344](../../../docs/adr/0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md)
//! decision 7), read from the committed [`NODES`] snapshot, which its own test holds to the register. The
//! register cannot say what is missing from it, so the check also reads the sources under `crates/` for
//! the names the code gives to nodes ([`named_nodes`]), and each must be in the register.

use std::path::Path;

use serde_json::Value;

use super::token_lint::walk;
use super::{Error, repo_root};
use crate::Finding;

const RULE: &str = "permissions-declared";

/// The committed documents, each covering one surface.
const DOCUMENTS: &[&str] = &[
    "docs/openapi-admin.json",
    "docs/openapi-edge.json",
    "docs/openapi.json",
    "docs/openapi-device.json",
];

/// The committed register of config nodes.
const NODES: &str = "docs/snapshots/config_nodes.txt";

/// Operations that cannot declare a permission yet, as `(document, "METHOD /path", reason)`.
pub const EXCEPTIONS: &[(&str, &str, &str)] = &[(
    "docs/openapi-admin.json",
    "GET /admin/keys",
    "an Owner-only role check with no catalogue permission until the role catalogue lands \
     (ADR-0294 decision 1)",
)];

/// The `METHOD /path` of each operation in `document` that declares nothing.
#[must_use]
pub fn undeclared(document: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let Some(paths) = document.get("paths").and_then(Value::as_object) else {
        return found;
    };
    for (path, item) in paths {
        let Some(item) = item.as_object() else {
            continue;
        };
        for (method, operation) in item {
            if !["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                continue;
            }
            if !declares(operation) {
                found.push(format!("{} {path}", method.to_uppercase()));
            }
        }
    }
    found
}

/// Whether one operation says who may call it.
fn declares(operation: &Value) -> bool {
    let named = |key: &str| match operation.get(key) {
        Some(Value::String(text)) => !text.trim().is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        _ => false,
    };
    if named("x-permission") || named("x-any-signed-in-person") {
        return true;
    }
    match operation.get("security").and_then(Value::as_array) {
        Some(requirements) if requirements.is_empty() => named("x-public-reason"),
        Some(requirements) => requirements.iter().any(|requirement| {
            requirement.as_object().is_some_and(|schemes| {
                schemes
                    .values()
                    .any(|roles| roles.as_array().is_some_and(|roles| !roles.is_empty()))
            })
        }),
        None => false,
    }
}

/// The findings for one document's undeclared operations, against the exceptions listed for it.
#[must_use]
pub fn findings_for(document_path: &str, undeclared: &[String]) -> Vec<Finding> {
    let listed: Vec<&str> = EXCEPTIONS
        .iter()
        .filter(|(document, _, _)| *document == document_path)
        .map(|(_, route, _)| *route)
        .collect();
    let mut findings: Vec<Finding> = undeclared
        .iter()
        .filter(|route| !listed.contains(&route.as_str()))
        .map(|route| {
            Finding::new(
                document_path,
                RULE,
                format!("`{route}` declares no permission"),
            )
            .with_hint(
                "add `x-permission` (a catalogue id, or \"self\" for a console self-service \
                 route) or, on the edge, `x-any-signed-in-person` with a reason, then regenerate \
                 the document through its test",
            )
        })
        .collect();
    findings.extend(
        listed
            .into_iter()
            .filter(|route| !undeclared.iter().any(|each| each == route))
            .map(|route| {
                Finding::new(
                    document_path,
                    RULE,
                    format!(
                        "`{route}` is listed as an exception but declares a permission or is gone"
                    ),
                )
                .with_hint("remove it from EXCEPTIONS in xtask/src/checks/permissions_declared.rs")
            }),
    );
    findings
}

/// The config nodes of `snapshot` with no permission line.
#[must_use]
pub fn undeclared_nodes(snapshot: &str) -> Vec<&str> {
    snapshot
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.contains('\t'))
        .filter(|key| {
            !snapshot.lines().any(|line| {
                line.strip_prefix(key)
                    .and_then(|rest| rest.strip_prefix("\tpermission="))
                    .is_some_and(|id| !id.is_empty())
            })
        })
        .collect()
}

/// The node names `source` gives: every `const NODE` that holds text, and every node read by its text
/// from a store's document, by the name such a document goes by in this code, `effective`.
#[must_use]
pub fn named_nodes(source: &str) -> Vec<&str> {
    let declared = source.split("const NODE:").skip(1).filter_map(|rest| {
        let (_kind, value) = rest.split(';').next()?.split_once('=')?;
        value.trim().strip_prefix('"')?.strip_suffix('"')
    });
    let read = source.split("effective").skip(1).filter_map(|rest| {
        let rest = rest.strip_prefix("()").unwrap_or(rest);
        let rest = rest.strip_prefix('?').unwrap_or(rest);
        let text = rest.trim_start().strip_prefix(".get(")?.trim_start();
        Some(text.strip_prefix('"')?.split_once('"')?.0)
    });
    declared.chain(read).collect()
}

/// The findings for the nodes `source` names that `snapshot` does not hold.
#[must_use]
pub fn unregistered_nodes(path: &str, source: &str, snapshot: &str) -> Vec<Finding> {
    let mut names = named_nodes(source);
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .filter(|name| !snapshot.lines().any(|line| line == *name))
        .map(|name| {
            Finding::new(
                path,
                RULE,
                format!("the `{name}` node is not in the register of config nodes"),
            )
            .with_hint(
                "add it, with its permission, to crates/pos-cloud-config/src/node_register.rs and \
                 regenerate docs/snapshots/config_nodes.txt",
            )
        })
        .collect()
}

/// The Rust files under each crate's `src`, relative to `root`.
fn crate_sources(root: &Path) -> Result<Vec<String>, Error> {
    let mut files = Vec::new();
    walk(root, &root.join("crates"), &mut files)?;
    files.retain(|file| {
        file.contains("/src/") && Path::new(file).extension().is_some_and(|kind| kind == "rs")
    });
    files.sort();
    Ok(files)
}

/// Runs the check over every committed document and the config nodes.
///
/// # Errors
///
/// When a document cannot be read or parsed.
pub fn run(_args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let mut findings = Vec::new();
    for document_path in DOCUMENTS {
        let text = std::fs::read_to_string(root.join(document_path))?;
        let document: Value = serde_json::from_str(&text)?;
        findings.extend(findings_for(document_path, &undeclared(&document)));
    }
    let nodes = std::fs::read_to_string(root.join(NODES))?;
    findings.extend(undeclared_nodes(&nodes).into_iter().map(|node| {
        Finding::new(
            NODES,
            RULE,
            format!("the `{node}` node declares no permission"),
        )
        .with_hint("give it one in crates/pos-cloud-config/src/node_register.rs")
    }));
    for file in crate_sources(&root)? {
        let source = std::fs::read_to_string(root.join(&file))?;
        findings.extend(unregistered_nodes(&file, &source, &nodes));
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{findings_for, named_nodes, undeclared, undeclared_nodes, unregistered_nodes};

    #[test]
    fn each_way_of_declaring_passes_and_a_bare_session_fails() {
        let document = json!({ "paths": {
            "/a": { "get": { "security": [{ "till_session": [] }], "x-permission": "sales.line.add" } },
            "/b": { "get": { "security": [{ "till_session": [] }], "x-any-signed-in-person": "the menu" } },
            "/c": { "post": { "security": [], "x-public-reason": "pairing" } },
            "/d": { "get": { "security": [{ "api_key": ["read_rollups"] }] } },
            "/e": { "get": { "security": [{ "session_cookie": [] }], "x-permission": "self" } },
            "/f": { "get": { "security": [{ "session_cookie": [] }] } },
            "/g": { "post": { "security": [] } },
            "/h": { "parameters": [] },
        }});
        assert_eq!(undeclared(&document), ["GET /f", "POST /g"]);
    }

    #[test]
    fn a_node_without_a_permission_line_fails() {
        let snapshot = "# head\nmenu\nmenu\torigin=authored\nmenu\tpermission=console.catalog.manage\n\
                        menu_screen\nmenu_screen\torigin=authored\n";
        assert_eq!(undeclared_nodes(snapshot), ["menu_screen"]);
    }

    #[test]
    fn a_node_the_code_names_and_the_register_does_not_fails() {
        let source = r#"
            pub const NODE: &'static str = "tabs";
            const NODE: &str = pos_proto::people::PublishedPermissions::NODE;
            let node = effective.get("order_relay");
            let zone = tree.effective()
                .get("locale");
            let qr = effective.get(PublishedQr::NODE);
        "#;
        assert_eq!(named_nodes(source), ["tabs", "order_relay", "locale"]);
        let findings = unregistered_nodes("a.rs", source, "locale\ntabs\nother\torder_relay\n");
        assert_eq!(findings.len(), 1);
    }

    #[test]
    fn an_exception_covers_its_route_and_a_stale_one_fails() {
        let admin = "docs/openapi-admin.json";
        assert!(findings_for(admin, &["GET /admin/keys".to_owned()]).is_empty());
        let stale = findings_for(admin, &[]);
        assert_eq!(stale.len(), 1, "the exception no longer matches");
        assert_eq!(
            findings_for("docs/openapi-edge.json", &["GET /x".to_owned()]).len(),
            1
        );
    }
}
