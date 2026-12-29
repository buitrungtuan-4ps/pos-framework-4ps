// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Every node of a store's configuration, with the permission writing its content needs and how it
//! comes to be
//! ([ADR-0344](../../../docs/adr/0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md)).
//!
//! A node is a top-level key of the published document. Each is one [`ConfigNode`] here, or a
//! capability flag of `pos-core`, which is a node of its own. The shared node publish
//! ([`publish_nodes`](crate::publish::publish_nodes)) and the scheduled one refuse a node this register
//! does not know ([`unregistered`]), so a node added without an entry fails the test of the route that
//! publishes it.
//!
//! The permission is the one the node's own authoring route asks. Where two routes write one node, it
//! is the narrower of the two. A setting that names a permission of its own
//! (`pos_proto::settings::OWN_PERMISSIONS`) asks that one as well.
//!
//! `docs/snapshots/config_nodes.txt` is this register, one fact per line; regenerate it with
//! `POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-cloud-config node_register`. `cargo xtask snapshot`
//! refuses a removal, and `cargo xtask permissions-declared` a node with no permission.

use pos_cloud_api::auth::console_rbac::ConsolePermission;
use pos_core::capability::Capability;

/// How a node's content comes to be (ADR-0344 decisions 2 and 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// A choice HQ makes. A rollback restores it.
    Authored,
    /// A choice HQ makes about the fleet's software. A rollback of the store's configuration leaves
    /// it as it is: an update is rolled back through its own rollout.
    Rollout,
    /// Written by the cloud from its own records. Nobody types it, and a rollback leaves it as it is.
    Compiled,
}

impl NodeKind {
    /// The kind's name in the snapshot.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Authored => "authored",
            Self::Rollout => "rollout",
            Self::Compiled => "compiled",
        }
    }
}

/// One node of a store's configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigNode {
    /// The node's key in the published document.
    pub key: &'static str,
    /// What writing its content needs.
    pub permission: ConsolePermission,
    /// How its content comes to be.
    pub kind: NodeKind,
}

const fn authored(key: &'static str, permission: ConsolePermission) -> ConfigNode {
    ConfigNode {
        key,
        permission,
        kind: NodeKind::Authored,
    }
}

const fn compiled(key: &'static str, permission: ConsolePermission) -> ConfigNode {
    ConfigNode {
        key,
        permission,
        kind: NodeKind::Compiled,
    }
}

const fn rollout(key: &'static str) -> ConfigNode {
    ConfigNode {
        key,
        permission: ConsolePermission::PublishOta,
        kind: NodeKind::Rollout,
    }
}

/// Every node but the capability flags, sorted by key.
pub const NODES: &[ConfigNode] = &[
    authored("backup", ConsolePermission::PublishConfig),
    authored("billing", ConsolePermission::PublishConfig),
    authored("campaigns", ConsolePermission::ManageCampaigns),
    authored("channels", ConsolePermission::PublishConfig),
    authored("config_history", ConsolePermission::PublishConfig),
    authored("counter", ConsolePermission::PublishConfig),
    rollout("device_ota"),
    authored("devices", ConsolePermission::ManageDevices),
    // Its symbol is a publish's, its corrections and learned numbers a legal document's.
    authored("einvoice", ConsolePermission::CorrectInvoices),
    compiled("erasures", ConsolePermission::ManageSubjects),
    authored("fees", ConsolePermission::PublishConfig),
    rollout("fleet_update"),
    authored("floor", ConsolePermission::ManageFloor),
    authored("integrations", ConsolePermission::ManageIntegrations),
    authored("inventory", ConsolePermission::ManageInventory),
    authored("kiosk", ConsolePermission::PublishConfig),
    authored("kitchen", ConsolePermission::PublishConfig),
    authored("layout", ConsolePermission::ManageCatalog),
    compiled("lease", ConsolePermission::ManageStores),
    authored("locale", ConsolePermission::PublishConfig),
    authored("menu", ConsolePermission::ManageCatalog),
    authored("menu_screen", ConsolePermission::PublishConfig),
    authored("order_channels", ConsolePermission::PublishConfig),
    authored("origins", ConsolePermission::PublishConfig),
    authored("package", ConsolePermission::ManagePackages),
    // Its one setting asks the Data Protection contact's permission as well (ADR-0362).
    authored("people", ConsolePermission::PublishConfig),
    compiled("permissions", ConsolePermission::ManagePeople),
    authored("printing", ConsolePermission::PublishConfig),
    authored("qr", ConsolePermission::PublishConfig),
    authored("reason_codes", ConsolePermission::ManageReasonCodes),
    authored("receipt", ConsolePermission::PublishConfig),
    // Raised beside a lease, so a replaced store server never reuses a receipt number.
    compiled("receipt_floor", ConsolePermission::ManageStores),
    authored("retention", ConsolePermission::PublishConfig),
    compiled("revoked_devices", ConsolePermission::ManageStores),
    authored("scan", ConsolePermission::PublishConfig),
    authored("session", ConsolePermission::PublishConfig),
    authored("shift", ConsolePermission::PublishConfig),
    authored("stations", ConsolePermission::ManageFloor),
    authored("store_lan_tls", ConsolePermission::PublishConfig),
    authored("store_profile", ConsolePermission::PublishConfig),
    authored("tabs", ConsolePermission::PublishConfig),
    authored("tax", ConsolePermission::ManageCatalog),
    authored("tender", ConsolePermission::PublishConfig),
    authored("tender_keys", ConsolePermission::PublishConfig),
    // The connections are the integrations screen's, the policies a publish's.
    authored("vendors", ConsolePermission::ManageIntegrations),
    authored("weighing", ConsolePermission::PublishConfig),
    authored("wording", ConsolePermission::PublishConfig),
];

/// The node `key` names, or `None` for a key no part of the framework publishes.
#[must_use]
pub fn node(key: &str) -> Option<ConfigNode> {
    NODES
        .iter()
        .find(|node| node.key == key)
        .copied()
        .or_else(|| {
            Capability::ALL
                .iter()
                .map(|capability| capability.meta().key)
                .find(|flag| *flag == key)
                .map(|flag| authored(flag, ConsolePermission::PublishConfig))
        })
}

/// The first of `keys` the register does not know. Every path that saves a store's configuration asks
/// this before it saves, so no node goes out without an answer to who may write it.
#[must_use]
pub fn unregistered(keys: &[String]) -> Option<&str> {
    keys.iter()
        .map(String::as_str)
        .find(|key| node(key).is_none())
}

/// The nodes the framework does not publish any more, or not yet, because no store does anything with
/// them ([ADR-0366](../../../docs/adr/0366-campaigns-are-not-offered-until-a-till-applies-them.md)):
/// every path that writes one refuses it, and a rollback leaves it as it is.
const WITHDRAWN: &[&str] = &["campaigns"];

/// Whether `key` is a node no path may write now.
#[must_use]
pub fn is_withdrawn(key: &str) -> bool {
    WITHDRAWN.contains(&key)
}

/// The register as `docs/snapshots/config_nodes.txt` holds it. A bare key is the contract: a published
/// document carries it and an edge on an older release reads it.
#[must_use]
pub fn render_snapshot() -> String {
    let flags = Capability::ALL
        .iter()
        .filter_map(|capability| node(capability.meta().key));
    let mut lines: Vec<String> = NODES
        .iter()
        .copied()
        .chain(flags)
        .flat_map(|node| {
            [
                node.key.to_owned(),
                format!("{}\torigin={}", node.key, node.kind.as_str()),
                format!("{}\tpermission={}", node.key, node.permission.meta().id),
            ]
        })
        .collect();
    lines.sort();
    format!(
        "# Generated from crates/pos-cloud-config/src/node_register.rs — do not edit.\n\
         # One line per fact. A bare key is a contract; tabbed lines are mutable metadata.\n{}\n",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::{NODES, NodeKind, WITHDRAWN, node, render_snapshot, unregistered};

    #[test]
    fn the_register_is_sorted_and_names_each_node_once() {
        assert!(NODES.windows(2).all(|pair| pair[0].key < pair[1].key));
    }

    #[test]
    fn every_setting_of_the_register_sits_in_a_known_node() {
        for setting in pos_proto::settings::register() {
            assert!(
                node(setting.node).is_some(),
                "{} has no entry",
                setting.node
            );
        }
    }

    #[test]
    fn a_draft_is_kept_only_of_a_node_hq_authors() {
        for key in crate::config_drafts::DRAFT_NODES {
            // The feature switches are one draft over the capability flags, each a node of its own.
            let known = key == "capabilities"
                || node(key).is_some_and(|node| node.kind == NodeKind::Authored);
            assert!(known, "{key} is not a node HQ authors");
        }
    }

    #[test]
    fn a_withdrawn_node_is_still_in_the_register() {
        assert!(WITHDRAWN.iter().all(|key| node(key).is_some()));
    }

    #[test]
    fn the_first_unknown_key_is_named() {
        let keys = |names: &[&str]| {
            names
                .iter()
                .map(|&name| name.to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(unregistered(&keys(&["menu", "tables_enabled"])), None);
        assert_eq!(unregistered(&keys(&["menu", "tables"])), Some("tables"));
    }

    #[test]
    fn a_capability_flag_is_a_node_and_an_unknown_key_is_not() {
        assert!(node("tables_enabled").is_some_and(|flag| flag.kind == NodeKind::Authored));
        assert_eq!(node("tables"), None);
    }

    #[test]
    fn the_snapshot_matches_the_committed_file() {
        let rendered = render_snapshot();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/snapshots/config_nodes.txt");
        if std::env::var_os("POS_UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &rendered).expect("write the config node snapshot");
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            rendered, committed,
            "regenerate with POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-cloud-config node_register"
        );
    }
}
