// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `vendors` node has two writers, and neither may overwrite the other's half.
//!
//! - **Vendor policies** ([ADR-0080](../../../docs/adr/0080-channels-and-payments.md) slice 4):
//!   `PUT /admin/config/vendors` and the `vendor_policies` batch write
//!   `pos_proto::channels::PublishedVendorPolicies`, `{"policies": [...]}`. Authored only; nothing
//!   on a store runs it yet.
//! - **Delivery connections**
//!   ([ADR-0215](../../../docs/adr/0215-a-delivery-order-names-its-vendor.md) decision 5): the
//!   integrations publish writes `pos_proto::vendors::PublishedVendors`, `{"vendors": [...]}`. The
//!   edge runs it: which vendors' orders the store takes, and whether staff confirm each.
//!
//! Both types read only their own field and ignore the other, so one object holding both is each
//! writer's node exactly as its type says. What broke was the write: a node publish replaces the
//! key on the Store layer whole, so a vendor-policy publish left `{"policies": [...]}`, which the
//! edge reads as a store taking no vendor at all, and an integrations publish dropped the policies.
//!
//! [`keep_other_writer`] is the rule: a Store-layer write of `vendors` keeps whichever of the two
//! fields it does not set from the node the Store layer already holds. It is composed inside the
//! conditional-write retry, as [`crate::qr_ordering::align`] is, so a retry keeps what is there then.

use serde_json::Value;

use crate::config_tree::{ConfigLevel, ConfigTreeState};

/// The node both writers set.
pub const VENDORS_NODE: &str = "vendors";

/// The two writers' fields: ADR-0215's delivery connections and ADR-0080's vendor policies.
pub const WRITER_FIELDS: [&str; 2] = ["vendors", "policies"];

/// `nodes`, with a `vendors` node it sets given back the writer field it does not set, from the
/// node the Store layer of `before` holds.
///
/// A write that sets no `vendors` node, a store with no Store-layer `vendors` object, and a value
/// that is not an object all come back as they went in. Only the two writer fields are kept, so a
/// writer still replaces everything else it publishes.
#[must_use]
pub fn keep_other_writer(
    before: Option<&ConfigTreeState>,
    mut nodes: Vec<(String, Value)>,
) -> Vec<(String, Value)> {
    let Some(held) = before
        .and_then(|state| state.layer(ConfigLevel::Store).get(VENDORS_NODE))
        .and_then(Value::as_object)
    else {
        return nodes;
    };
    for (key, value) in &mut nodes {
        let Value::Object(written) = value else {
            continue;
        };
        if key != VENDORS_NODE {
            continue;
        }
        for field in WRITER_FIELDS {
            if !written.contains_key(field)
                && let Some(kept) = held.get(field)
            {
                written.insert(field.to_owned(), kept.clone());
            }
        }
    }
    nodes
}

#[cfg(test)]
mod tests {
    use super::{VENDORS_NODE, keep_other_writer};
    use crate::config_tree::ConfigTreeState;
    use pos_proto::channels::PublishedVendorPolicies;
    use pos_proto::vendors::PublishedVendors;
    use serde_json::{Value, json};

    /// A tree whose Store layer is `store` and whose other layers are empty.
    fn tree(store: Value) -> ConfigTreeState {
        ConfigTreeState {
            layers: [json!({}), json!({}), store, json!({})],
            history: Vec::new(),
            k: 8,
        }
    }

    fn connections() -> Value {
        json!([{
            "vendor_id": "00000000000000000000000001",
            "display_name": "Sandbox delivery",
            "staff_confirm": true,
            "prep_minutes": 20
        }])
    }

    fn policies() -> Value {
        json!([{
            "vendor": "Sandbox delivery",
            "enabled": true,
            "availability": "VENDOR_AVAILABILITY_BUSY",
            "prep_minutes": 25,
            "suppressed_items": []
        }])
    }

    fn written(nodes: &[(String, Value)]) -> &Value {
        nodes
            .iter()
            .find(|(key, _)| key == VENDORS_NODE)
            .map(|(_, value)| value)
            .expect("the vendors node")
    }

    #[test]
    fn a_policy_publish_keeps_the_delivery_connections_the_store_runs() {
        let before = tree(json!({ "vendors": { "vendors": connections() } }));
        let nodes = keep_other_writer(
            Some(&before),
            vec![(VENDORS_NODE.to_owned(), json!({ "policies": policies() }))],
        );
        let node = written(&nodes);
        assert_eq!(node["vendors"], connections());
        assert_eq!(node["policies"], policies());
        // The edge reads the connections it ran before, not an empty list.
        let run: PublishedVendors = serde_json::from_value(node.clone()).expect("edge shape");
        assert_eq!(run.vendors().len(), 1);
        assert!(run.is_valid());
        // And the console reads the policies it wrote.
        let authored: PublishedVendorPolicies =
            serde_json::from_value(node.clone()).expect("policy shape");
        assert_eq!(authored.policies().len(), 1);
    }

    #[test]
    fn an_integrations_publish_keeps_the_vendor_policies() {
        let before = tree(json!({ "vendors": { "policies": policies(), "vendors": [] } }));
        let nodes = keep_other_writer(
            Some(&before),
            vec![(VENDORS_NODE.to_owned(), json!({ "vendors": connections() }))],
        );
        let node = written(&nodes);
        assert_eq!(
            node["vendors"],
            connections(),
            "the writer's own field wins"
        );
        assert_eq!(node["policies"], policies());
    }

    #[test]
    fn a_writer_still_replaces_its_own_field_and_other_nodes_pass_through() {
        let before = tree(json!({
            "vendors": { "policies": policies(), "vendors": connections() },
            "tender": { "accepted": ["PAYMENT_METHOD_CASH"] }
        }));
        let nodes = keep_other_writer(
            Some(&before),
            vec![
                (VENDORS_NODE.to_owned(), json!({ "policies": [] })),
                ("tender".to_owned(), json!({ "accepted": [] })),
            ],
        );
        assert_eq!(written(&nodes)["policies"], json!([]));
        assert_eq!(written(&nodes)["vendors"], connections());
        assert_eq!(nodes[1].1, json!({ "accepted": [] }));
    }

    #[test]
    fn nothing_held_or_nothing_written_comes_back_unchanged() {
        let write = vec![(VENDORS_NODE.to_owned(), json!({ "policies": [] }))];
        assert_eq!(keep_other_writer(None, write.clone()), write);
        assert_eq!(
            keep_other_writer(Some(&tree(json!({}))), write.clone()),
            write
        );
        let before = tree(json!({ "vendors": { "vendors": connections() } }));
        let other = vec![("tender".to_owned(), json!({ "accepted": [] }))];
        assert_eq!(keep_other_writer(Some(&before), other.clone()), other);
    }
}
