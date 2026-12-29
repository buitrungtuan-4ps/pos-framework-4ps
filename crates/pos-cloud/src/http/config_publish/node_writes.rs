// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a person may change by writing a whole layer, or by rolling a store back: each node by its
//! own permission
//! ([ADR-0344](../../../../../docs/adr/0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md)
//! decisions 3 to 6). The register that answers is [`node_register`](pos_cloud_config::node_register).

use axum::response::Response;
use pos_cloud_api::response::{api_error_with_details, permission_denied_at};
use pos_proto::error::ErrorStatus;
use pos_proto::ids::ConfigVersionId;
use serde_json::{Map, Value};

use super::redaction::config_redacted_for;
use crate::auth::admin::AdminRole;
use crate::auth::console_rbac::role_grants;
use crate::config_tree::{CapabilityValidator, ConfigTree, PublishedVersion};
use pos_cloud_config::node_register::{
    ConfigNode, NODES, NodeKind, is_withdrawn, kept_fields, node,
};
use pos_cloud_config::publish::not_applied;

/// A layer as it is to be stored, and the nodes it changes.
#[derive(Debug)]
pub(in crate::http) struct LayerWrite {
    pub(in crate::http) layer: Value,
    pub(in crate::http) changed: Vec<String>,
}

/// The layer `role` wrote over `stored`, or the refusal its first node out of reach earns.
///
/// A node sent back as `role` reads it is no write of it, and is kept as it is stored: a price or a
/// name the reader is not shown is neither lost nor blanked by an edit beside it (decision 4). Every
/// other node that is added, changed or removed needs its own permission; a compiled node is typed by
/// nobody, and a node the register does not know is refused.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the refusal the caller returns"
)]
pub(in crate::http) fn layer_write(
    role: AdminRole,
    stored: &Value,
    written: Value,
) -> Result<LayerWrite, Response> {
    let Value::Object(mut layer) = written else {
        // Not an object: the validator refuses it with the sentence it gives every such document.
        return Ok(LayerWrite {
            layer: written,
            changed: Vec::new(),
        });
    };
    let read = config_redacted_for(stored, role);
    let mut changed = Vec::new();
    for key in keys_of(stored, &layer) {
        if layer.get(&key) == read.get(&key) {
            match stored.get(&key) {
                Some(value) => layer.insert(key, value.clone()),
                None => layer.remove(&key),
            };
            continue;
        }
        match node(&key) {
            None => {
                return Err(refused(
                    &key,
                    "UNKNOWN_NODE",
                    "is not a part of a store's configuration",
                ));
            }
            Some(entry) if entry.kind == NodeKind::Compiled => {
                return Err(refused(
                    &key,
                    "COMPILED_NODE",
                    "is written by the cloud from its own records and cannot be typed",
                ));
            }
            Some(entry) => {
                held(role, entry)?;
                if is_withdrawn(&key) {
                    return Err(not_applied(&key));
                }
            }
        }
        changed.push(key);
    }
    Ok(LayerWrite {
        layer: Value::Object(layer),
        changed,
    })
}

/// What a rollback did: the version it minted, the nodes it changed, and the ones it left alone.
#[derive(Debug)]
pub(in crate::http) struct RestoredNodes {
    pub(in crate::http) new_id: ConfigVersionId,
    pub(in crate::http) changed: Vec<String>,
    pub(in crate::http) kept: Vec<String>,
}

/// Restores `restored` onto `tree` as `new_version_id`, for `role`: the choices come back, each by
/// its own permission, and what [`keep_current`] names stays (decision 5). Saves nothing.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the refusal the caller returns"
)]
pub(in crate::http) fn restore_choices(
    role: AdminRole,
    tree: &mut ConfigTree<CapabilityValidator>,
    restored: &PublishedVersion,
    new_version_id: ConfigVersionId,
) -> Result<RestoredNodes, Response> {
    let before = tree.effective();
    let mut kept = Vec::new();
    let new_id = tree.restore_version(restored, new_version_id, |document| {
        kept = keep_current(document, &before);
    });
    let changed = rollback_write(role, &before, tree.current_effective().unwrap_or(&before))?;
    Ok(RestoredNodes {
        new_id,
        changed,
        kept,
    })
}

/// Puts back into `restored` what a rollback leaves as it is, and names what an earlier version would
/// have changed (ADR-0344 decision 5 and amendment 1): by key, the nodes the cloud compiles from its own
/// records, the software rollout, and a node no store applies (ADR-0366); as `node.field`, the
/// [`kept_fields`] of the nodes HQ authors.
fn keep_current(restored: &mut Value, current: &Value) -> Vec<String> {
    let Some(document) = restored.as_object_mut() else {
        return Vec::new();
    };
    let fields = kept_fields(&pos_proto::settings::register());
    let mut kept = Vec::new();
    for entry in NODES {
        let now = current.get(entry.key);
        if entry.kind != NodeKind::Authored || is_withdrawn(entry.key) {
            if put_back(document, entry.key, now) {
                kept.push(entry.key.to_owned());
            }
            continue;
        }
        for &field in fields.get(entry.key).into_iter().flatten() {
            let now = now.and_then(|node| node.get(field));
            if now.is_some() && !document.contains_key(entry.key) {
                document.insert(entry.key.to_owned(), Value::Object(Map::new()));
            }
            let node = document.get_mut(entry.key).and_then(Value::as_object_mut);
            if node.is_some_and(|node| put_back(node, field, now)) {
                kept.push(format!("{}.{field}", entry.key));
            }
        }
        // Left with nothing, a node the store does not have now is not brought back.
        if current.get(entry.key).is_none()
            && document
                .get(entry.key)
                .and_then(Value::as_object)
                .is_some_and(Map::is_empty)
        {
            document.remove(entry.key);
        }
    }
    kept
}

/// Makes `key` of `object` what it is `now`, and says whether that changed it.
fn put_back(object: &mut Map<String, Value>, key: &str, now: Option<&Value>) -> bool {
    if object.get(key) == now {
        return false;
    }
    match now {
        Some(value) => object.insert(key.to_owned(), value.clone()),
        None => object.remove(key),
    };
    true
}

/// The nodes a rollback from `current` to `restored` changes, or the refusal the first one `role` may
/// not write earns. A key no longer in the register asks what the rollback itself asks: it comes from
/// the store's own history, so nothing new is written.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the refusal the caller returns"
)]
fn rollback_write(
    role: AdminRole,
    current: &Value,
    restored: &Value,
) -> Result<Vec<String>, Response> {
    let empty = Map::new();
    let mut changed = Vec::new();
    for key in keys_of(current, restored.as_object().unwrap_or(&empty)) {
        if current.get(&key) == restored.get(&key) {
            continue;
        }
        if let Some(entry) = node(&key) {
            held(role, entry)?;
        }
        changed.push(key);
    }
    Ok(changed)
}

/// The keys of both documents, each once, in order.
fn keys_of(one: &Value, other: &Map<String, Value>) -> Vec<String> {
    let mut keys: Vec<String> = one
        .as_object()
        .into_iter()
        .flat_map(Map::keys)
        .chain(other.keys())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the refusal the caller returns"
)]
fn held(role: AdminRole, entry: ConfigNode) -> Result<(), Response> {
    if role_grants(role, entry.permission) {
        Ok(())
    } else {
        Err(permission_denied_at(entry.permission.meta().id, entry.key))
    }
}

fn refused(key: &str, reason: &str, why: &str) -> Response {
    api_error_with_details(
        ErrorStatus::InvalidArgument,
        format!("`{key}` {why}"),
        &[(key, reason)],
    )
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;

    use super::{keep_current, layer_write, rollback_write};
    use crate::auth::admin::AdminRole;

    fn stored() -> serde_json::Value {
        json!({
            "tips_enabled": true,
            "menu": { "items": ["a"] },
            "permissions": { "staff": [{ "id": "01J", "name": "Demo", "code": "9", "pin_phc": "hash" }] },
        })
    }

    /// ADR-0344 amendment 1: a rollback brings HQ's choices on the `einvoice` node back, and leaves what
    /// the cloud wrote there as it is, absent fields included.
    #[test]
    fn a_rollback_keeps_what_the_cloud_wrote_on_the_einvoice_node() {
        let now = json!({ "einvoice": {
            "delay_minutes": 5, "symbol": "B", "correction_decisions": [{ "bill_id": "2" }],
            "vendor_numbers": [{ "bill_id": "2" }],
        } });
        let mut document = json!({ "einvoice": {
            "delay_minutes": 9, "symbol": "A", "offline_symbol": "C",
            "vendor_numbers": [{ "bill_id": "2" }],
        } });
        assert_eq!(
            keep_current(&mut document, &now),
            [
                "einvoice.correction_decisions",
                "einvoice.offline_symbol",
                "einvoice.symbol"
            ]
        );
        assert_eq!(
            document,
            json!({ "einvoice": {
                "delay_minutes": 9, "symbol": "B", "correction_decisions": [{ "bill_id": "2" }],
                "vendor_numbers": [{ "bill_id": "2" }],
            } })
        );

        // A version from before the node was there.
        let mut document = json!({});
        keep_current(
            &mut document,
            &json!({ "einvoice": { "delay_minutes": 5, "symbol": "B" } }),
        );
        assert_eq!(document, json!({ "einvoice": { "symbol": "B" } }));

        // A store that has no such node now.
        let mut document = json!({ "einvoice": { "delay_minutes": 9, "symbol": "A" } });
        assert_eq!(keep_current(&mut document, &json!({})), ["einvoice.symbol"]);
        assert_eq!(document, json!({ "einvoice": { "delay_minutes": 9 } }));
        let mut document = json!({ "einvoice": { "symbol": "A" } });
        assert_eq!(keep_current(&mut document, &json!({})), ["einvoice.symbol"]);
        assert_eq!(document, json!({}));
    }

    /// Changing a setting that needs a recorded confirmation is its own act (ADR-0169), so a rollback
    /// neither turns one on nor off.
    #[test]
    fn a_rollback_keeps_every_setting_that_needs_a_confirmation() {
        for setting in pos_proto::settings::register() {
            let Some(confirm) = setting.confirm else {
                continue;
            };
            let with =
                |value: &serde_json::Value| json!({ setting.node: { setting.field: value } });
            // A number confirmed when lowered is kept in either direction too (ADR-0374).
            let (one, other) = match confirm.when.value() {
                Some(value) => (json!(value), json!("OTHER")),
                None => (json!(60), json!(365)),
            };
            for (now, older) in [(&one, &other), (&other, &one)] {
                let mut document = with(older);
                let kept = keep_current(&mut document, &with(now));
                assert_eq!(kept, [format!("{}.{}", setting.node, setting.field)]);
                assert_eq!(document, with(now));
            }
        }
    }

    #[test]
    fn a_layer_sent_back_as_it_was_read_changes_nothing_and_loses_nothing() {
        for role in [AdminRole::Owner, AdminRole::Admin, AdminRole::Ops] {
            let read = super::config_redacted_for(&stored(), role);
            let write = layer_write(role, &stored(), read).expect("nothing is written");
            assert_eq!(write.layer, stored(), "{role:?}");
            assert!(write.changed.is_empty(), "{role:?}");
        }
    }

    #[test]
    fn an_edit_beside_a_withheld_node_keeps_it() {
        let mut edited = super::config_redacted_for(&stored(), AdminRole::Ops);
        edited["tips_enabled"] = json!(false);
        let write = layer_write(AdminRole::Ops, &stored(), edited).expect("a flag is Ops' to set");
        assert_eq!(write.changed, ["tips_enabled"]);
        assert_eq!(write.layer["menu"], stored()["menu"]);
        assert_eq!(write.layer["permissions"], stored()["permissions"]);
    }

    #[test]
    fn a_node_asks_its_own_permission_whether_it_is_added_changed_or_removed() {
        let edit = |role, change: fn(&mut serde_json::Value)| {
            let mut layer = super::config_redacted_for(&stored(), role);
            change(&mut layer);
            layer_write(role, &stored(), layer).map_err(|refusal| refusal.status())
        };
        let removed = |layer: &mut serde_json::Value| {
            layer.as_object_mut().expect("an object").remove("menu");
        };
        for change in [
            |layer: &mut serde_json::Value| layer["menu"] = json!({ "items": [] }),
            |layer: &mut serde_json::Value| layer["inventory"] = json!({ "ingredients": [] }),
        ] {
            let refused = edit(AdminRole::Ops, change).expect_err("Ops does not author this node");
            assert_eq!(refused, StatusCode::FORBIDDEN);
            assert!(edit(AdminRole::Admin, change).is_ok());
        }
        // An Admin reads the menu, so leaving it out removes it. Ops is not shown it, so it is kept.
        let write = edit(AdminRole::Admin, removed).expect("an Admin authors the menu");
        assert_eq!(write.changed, ["menu"]);
        assert_eq!(write.layer.get("menu"), None);
        let write = edit(AdminRole::Ops, removed).expect("nothing is written");
        assert!(write.changed.is_empty());
        assert_eq!(write.layer, stored());
    }

    #[test]
    fn campaigns_are_left_as_they_stand_and_never_written() {
        let holding = json!({ "tips_enabled": true, "campaigns": { "campaigns": [] } });
        let mut beside = holding.clone();
        beside["tips_enabled"] = json!(false);
        let write = layer_write(AdminRole::Owner, &holding, beside).expect("a flag is set");
        assert_eq!(write.changed, ["tips_enabled"]);
        assert_eq!(write.layer["campaigns"], holding["campaigns"]);

        let mut changed = holding.clone();
        changed["campaigns"]["note"] = json!(1);
        let refused = layer_write(AdminRole::Owner, &holding, changed).expect_err("not applied");
        assert_eq!(refused.status(), StatusCode::CONFLICT);

        let mut restored = json!({ "tips_enabled": false, "campaigns": { "note": "earlier" } });
        assert_eq!(keep_current(&mut restored, &holding), ["campaigns"]);
        assert_eq!(restored["campaigns"], holding["campaigns"]);
    }

    #[test]
    fn a_compiled_node_and_an_unknown_one_are_typed_by_nobody() {
        for (key, value) in [
            ("permissions", json!({ "staff": [] })),
            ("not_a_node", json!(1)),
        ] {
            let mut layer = super::config_redacted_for(&stored(), AdminRole::Owner);
            layer[key] = value;
            let refused = layer_write(AdminRole::Owner, &stored(), layer)
                .expect_err("no role types this node");
            assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{key}");
        }
    }

    #[test]
    fn a_rollback_leaves_compiled_nodes_and_the_rollout_as_they_are() {
        let current = json!({ "permissions": { "staff": [] }, "revoked_devices": { "device_ids": ["d"] }, "tips_enabled": false });
        let mut restored = json!({ "permissions": { "staff": ["left"] }, "fleet_update": { "ring": 1 }, "tips_enabled": true });
        assert_eq!(
            keep_current(&mut restored, &current),
            ["fleet_update", "permissions", "revoked_devices"]
        );
        assert_eq!(
            restored,
            json!({ "permissions": { "staff": [] }, "revoked_devices": { "device_ids": ["d"] }, "tips_enabled": true })
        );
        let changed = rollback_write(AdminRole::Ops, &current, &restored).expect("a flag is Ops'");
        assert_eq!(changed, ["tips_enabled"]);
    }

    /// A past version names its staff by id alone (ADR-0362), a list no till could sign anybody in with.
    #[test]
    fn a_rollback_never_restores_a_staff_list_of_ids() {
        let past = json!({ "permissions": { "staff": [{ "id": "1" }] } });
        let live =
            json!({ "permissions": { "staff": [{ "id": "1", "code": "C01", "name": "Fake" }] } });
        let mut restored = past.clone();
        keep_current(&mut restored, &live);
        assert_eq!(restored, live);
        let mut restored = past;
        keep_current(&mut restored, &json!({}));
        assert_eq!(
            restored,
            json!({}),
            "a store with no staff published gets none"
        );
    }

    #[test]
    fn a_rollback_asks_the_permission_of_each_node_it_changes() {
        let (current, restored) = (json!({ "menu": 1 }), json!({ "menu": 2 }));
        assert!(rollback_write(AdminRole::Ops, &current, &restored).is_err());
        assert!(rollback_write(AdminRole::Admin, &current, &restored).is_ok());
    }
}
