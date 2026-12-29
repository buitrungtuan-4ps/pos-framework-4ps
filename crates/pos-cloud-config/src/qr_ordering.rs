// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! QR ordering is one switch
//! ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 5).
//!
//! The capability flag `qr_ordering_enabled` is the switch ([`SWITCH`]), and two more things follow it:
//! `qr.enabled` on the `qr` node, and the QR channel in a published `channels` list. The cloud's guest intake (`pos_cloud::qr_http`) reads it,
//! and the edge refuses a QR order where it is published off, with `qr.enabled` off beside it,
//! which tells it from the flag as it stood before the switch; where a store's configuration does
//! not carry the switch, the edge decides by the channel list, as before. The other two follow the
//! switch, so that an edge on an earlier release, which reads only the channel list, and anything
//! still reading `qr.enabled` agree with it:
//!
//! - **`qr.enabled`** is set to the switch whenever the switch is written, and on every write of
//!   the `qr` node. A `qr` write that names `enabled` is a write of the switch, so an older
//!   console's checkbox and a cohort copy of a store's `qr` node still do what they did.
//! - **The QR channel** is added to a published `channels` list while the switch is on, and taken
//!   out while it is off, on every write of the switch or of the list ([`compose_channels`]). What
//!   a list means does not change. An absent list is every channel, so nothing is published for
//!   it; an empty list is no channel, so it stays empty; and a list holding only the QR channel
//!   keeps it when the switch goes off, since an empty list would refuse every order.
//!
//! [`align`] does both for a write to the Store layer, inside the write's conditional-write retry,
//! so it composes on what the tree holds at that moment.
//!
//! Nothing here is personal data: switches, channel tokens and store ids.

use serde_json::{Map, Value};

use pos_core::capability::{Capability, CapabilityContext};
use pos_proto::SalesChannel;
use pos_proto::channels::PublishedChannels;
use pos_proto::qr::PublishedQr;
use pos_proto::wire_enum::WireEnum;

use crate::config_tree::merge::merge_layers;
use crate::config_tree::{ConfigLevel, ConfigTreeState};

/// The switch: the capability flag a store's document carries it under.
pub const SWITCH: &str = Capability::QrOrdering.meta().key;

const QR_NODE: &str = "qr";
/// The field of the `qr` node that follows the switch.
const QR_ENABLED: &str = "enabled";
/// The node whose QR channel follows the switch.
const CHANNELS_NODE: &str = "channels";
/// The list a `channels` node carries.
const CHANNELS_ENABLED: &str = "enabled";

/// The QR channel's wire token, as a `channels` list names it.
fn qr_channel() -> &'static str {
    SalesChannel::Qr.as_wire()
}

/// Whether QR ordering is on in a store's document: its switch, or the switch's declared default
/// (off) when the document does not set it. Read through the one capability reader, as the edge
/// reads it.
#[must_use]
pub fn switch_of(document: &Value) -> bool {
    CapabilityContext::from_flags(|key| document.get(key).and_then(Value::as_bool))
        .enabled(Capability::QrOrdering)
}

/// Whether `qr.enabled` reads as on, as every reader of the node takes it: on
/// unless it is `false`, so an absent or unreadable value is on.
fn qr_enabled_reads_on(document: &Value) -> bool {
    enabled_named_by(document.get(QR_NODE)) != Some(false)
}

/// The `enabled` a `qr` node names, read as the edge reads the node ([`PublishedQr::guardrails`]):
/// `None` where it names none, or names something other than `true` or `false`.
fn enabled_named_by(qr: Option<&Value>) -> Option<bool> {
    qr.and_then(PublishedQr::guardrails)
        .and_then(|qr| qr.enabled)
}

/// A `channels` node's list as the edge reads it, every token as written: `None` for a node the
/// edge cannot read, which restricts no channel.
fn listed(node: &Value) -> Option<Vec<String>> {
    // Through the JSON text, as the edge parses every node.
    let text = serde_json::to_string(node).ok()?;
    let published: PublishedChannels = serde_json::from_str(&text).ok()?;
    Some(
        published
            .enabled()
            .iter()
            .map(|channel| channel.as_wire().to_owned())
            .collect(),
    )
}

/// A document's published channel list, or `None` when it has none, or one the edge cannot read:
/// either restricts no channel.
fn channel_list(document: &Value) -> Option<Vec<String>> {
    document.get(CHANNELS_NODE).and_then(listed)
}

/// A published channel list with its QR channel following the switch at `on`, without changing
/// what the list means: an empty list stays empty, because it is a store that takes no channel,
/// and a list holding only the QR channel keeps it when the switch is off, because taking it out
/// would empty the list and refuse every order. Every other token is kept, in its order.
#[must_use]
pub fn compose_channels(list: &[String], on: bool) -> Vec<String> {
    let qr = qr_channel();
    let has_qr = list.iter().any(|token| token == qr);
    if list.is_empty() || on == has_qr {
        return list.to_vec();
    }
    if on {
        let mut composed = list.to_vec();
        composed.push(qr.to_owned());
        return composed;
    }
    let rest: Vec<String> = list.iter().filter(|token| *token != qr).cloned().collect();
    if rest.is_empty() { list.to_vec() } else { rest }
}

/// A channel list as the node carries it.
fn list_value(list: Vec<String>) -> Value {
    Value::Array(list.into_iter().map(Value::String).collect())
}

/// The object a node holds on the Store layer, or an empty one: the base a following write of that
/// node keeps the other fields of.
fn store_layer_object(before: Option<&ConfigTreeState>, node: &str) -> Map<String, Value> {
    before
        .and_then(|state| state.layer(ConfigLevel::Store).get(node))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Every layer of a tree merged: what the next version is composed from.
fn effective_of(state: &ConfigTreeState) -> Value {
    let [tenant, brand, store, device] = &state.layers;
    merge_layers(&[tenant, brand, store, device])
}

/// The nodes a write to a store's Store layer sets once the switch, `qr.enabled` and the QR
/// channel agree.
///
/// `nodes` is what the write sets; `before` is the store's tree as the write read it, `None` for a
/// store never published to. A write that touches none of the three comes back as it went in.
/// Otherwise:
///
/// - the switch is the one the write sets, or, for a `qr` write that names `enabled`, that value,
///   which is then written as the switch too; failing both, it is the store's own;
/// - a `qr` node the write sets is given `enabled` equal to the switch, and a store whose
///   `qr.enabled` reads otherwise gets its Store-layer `qr` node with `enabled` set, and its other
///   fields kept;
/// - a `channels` list the write sets, or else the store's published list, has its QR channel
///   composed by [`compose_channels`], and a store-held list that changes is written back with the
///   node's other fields kept.
#[must_use]
pub fn align(
    before: Option<&ConfigTreeState>,
    mut nodes: Vec<(String, Value)>,
) -> Vec<(String, Value)> {
    let sets = |key: &str| nodes.iter().any(|(node, _)| node == key);
    let (sets_switch, sets_qr, sets_channels) = (sets(SWITCH), sets(QR_NODE), sets(CHANNELS_NODE));
    if !(sets_switch || sets_qr || sets_channels) {
        return nodes;
    }
    let document = before.map_or_else(|| Value::Object(Map::new()), effective_of);
    let value_of = |nodes: &[(String, Value)], key: &str| {
        nodes
            .iter()
            .find(|(node, _)| node == key)
            .map(|(_, value)| value.clone())
    };
    let written_switch = value_of(&nodes, SWITCH).and_then(|value| value.as_bool());
    let named_by_qr = enabled_named_by(value_of(&nodes, QR_NODE).as_ref());
    let on = written_switch
        .or(named_by_qr)
        .unwrap_or_else(|| switch_of(&document));
    if written_switch.is_none() && named_by_qr.is_some() {
        nodes.push((SWITCH.to_owned(), Value::Bool(on)));
    }

    // `qr.enabled`.
    if sets_qr {
        for (node, value) in &mut nodes {
            if node == QR_NODE
                && let Value::Object(qr) = value
            {
                qr.insert(QR_ENABLED.to_owned(), Value::Bool(on));
            }
        }
    } else if qr_enabled_reads_on(&document) != on {
        let mut qr = store_layer_object(before, QR_NODE);
        qr.insert(QR_ENABLED.to_owned(), Value::Bool(on));
        nodes.push((QR_NODE.to_owned(), Value::Object(qr)));
    }

    // The QR channel.
    if sets_channels {
        for (node, value) in &mut nodes {
            if node != CHANNELS_NODE {
                continue;
            }
            if let Some(list) = listed(value)
                && let Value::Object(channels) = value
            {
                channels.insert(
                    CHANNELS_ENABLED.to_owned(),
                    list_value(compose_channels(&list, on)),
                );
            }
        }
    } else if let Some(list) = channel_list(&document) {
        let composed = compose_channels(&list, on);
        if composed != list {
            let mut channels = store_layer_object(before, CHANNELS_NODE);
            channels.insert(CHANNELS_ENABLED.to_owned(), list_value(composed));
            nodes.push((CHANNELS_NODE.to_owned(), Value::Object(channels)));
        }
    }
    nodes
}

#[cfg(test)]
mod tests {
    use super::{SWITCH, align, compose_channels, switch_of};
    use crate::config_tree::ConfigTreeState;
    use serde_json::{Value, json};

    fn tokens(list: &[&str]) -> Vec<String> {
        list.iter().map(|token| (*token).to_owned()).collect()
    }

    /// A tree whose Store layer is `store` and whose other layers are empty.
    fn tree(store: Value) -> ConfigTreeState {
        ConfigTreeState {
            layers: [json!({}), json!({}), store, json!({})],
            history: Vec::new(),
            k: 8,
        }
    }

    fn node<'a>(nodes: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
        nodes
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    #[test]
    fn the_switch_is_off_until_a_document_sets_it() {
        assert!(!switch_of(&json!({})));
        assert!(!switch_of(&json!({ "qr_ordering_enabled": false })));
        assert!(switch_of(&json!({ "qr_ordering_enabled": true })));
    }

    #[test]
    fn the_qr_channel_follows_the_switch_without_changing_what_a_list_means() {
        let dine_in = tokens(&["SALES_CHANNEL_DINE_IN"]);
        let with_qr = tokens(&["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"]);
        assert_eq!(compose_channels(&dine_in, true), with_qr);
        assert_eq!(compose_channels(&with_qr, false), dine_in);
        assert_eq!(compose_channels(&with_qr, true), with_qr);
        assert_eq!(compose_channels(&dine_in, false), dine_in);
        // An empty list takes no channel, and stays so.
        assert_eq!(compose_channels(&[], true), Vec::<String>::new());
        // A list of the QR channel alone keeps it: an empty list would refuse every order.
        let only_qr = tokens(&["SALES_CHANNEL_QR"]);
        assert_eq!(compose_channels(&only_qr, false), only_qr);
        // A token from a newer cloud is kept, in its place.
        let newer = tokens(&["SALES_CHANNEL_KIOSK", "SALES_CHANNEL_QR"]);
        assert_eq!(
            compose_channels(&newer, false),
            tokens(&["SALES_CHANNEL_KIOSK"])
        );
    }

    #[test]
    fn a_write_that_touches_none_of_the_three_is_left_as_it_is() {
        let before = tree(json!({ "qr": { "enabled": false } }));
        let nodes = vec![("menu".to_owned(), json!({ "channels": [] }))];
        assert_eq!(align(Some(&before), nodes.clone()), nodes);
    }

    #[test]
    fn turning_the_switch_off_turns_qr_enabled_off_and_takes_the_channel_out() {
        let before = tree(json!({
            "qr": { "staff_confirmation_required": false },
            "channels": { "enabled": ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"] },
        }));
        let nodes = align(Some(&before), vec![(SWITCH.to_owned(), json!(false))]);
        assert_eq!(node(&nodes, SWITCH), Some(&json!(false)));
        assert_eq!(
            node(&nodes, "qr"),
            Some(&json!({ "staff_confirmation_required": false, "enabled": false })),
            "the guardrails are kept"
        );
        assert_eq!(
            node(&nodes, "channels"),
            Some(&json!({ "enabled": ["SALES_CHANNEL_DINE_IN"] }))
        );
    }

    #[test]
    fn turning_it_on_adds_the_channel_and_leaves_an_unset_qr_enabled_alone() {
        let before = tree(json!({ "channels": { "enabled": ["SALES_CHANNEL_DINE_IN"] } }));
        let nodes = align(Some(&before), vec![(SWITCH.to_owned(), json!(true))]);
        assert_eq!(
            node(&nodes, "qr"),
            None,
            "an absent `qr.enabled` already reads as on"
        );
        assert_eq!(
            node(&nodes, "channels"),
            Some(&json!({ "enabled": ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"] }))
        );
        // A store with no list takes every channel already, and is given none.
        let nodes = align(
            Some(&tree(json!({}))),
            vec![(SWITCH.to_owned(), json!(true))],
        );
        assert_eq!(nodes, vec![(SWITCH.to_owned(), json!(true))]);
    }

    #[test]
    fn a_qr_write_naming_enabled_writes_the_switch_and_one_that_does_not_takes_it() {
        let before = tree(json!({ "qr_ordering_enabled": true }));
        let named = align(
            Some(&before),
            vec![(
                "qr".to_owned(),
                json!({ "enabled": false, "per_table_limit": 5 }),
            )],
        );
        assert_eq!(node(&named, SWITCH), Some(&json!(false)));
        assert_eq!(
            node(&named, "qr"),
            Some(&json!({ "enabled": false, "per_table_limit": 5 }))
        );

        let unnamed = align(
            Some(&before),
            vec![("qr".to_owned(), json!({ "per_table_limit": 5 }))],
        );
        assert_eq!(node(&unnamed, SWITCH), None, "the switch is not written");
        assert_eq!(
            node(&unnamed, "qr"),
            Some(&json!({ "per_table_limit": 5, "enabled": true }))
        );
    }

    #[test]
    fn a_channel_list_written_follows_the_switch_the_store_has() {
        let before = tree(json!({ "qr_ordering_enabled": false }));
        let nodes = align(
            Some(&before),
            vec![(
                "channels".to_owned(),
                json!({ "enabled": ["SALES_CHANNEL_QR", "SALES_CHANNEL_TAKEAWAY"] }),
            )],
        );
        assert_eq!(
            node(&nodes, "channels"),
            Some(&json!({ "enabled": ["SALES_CHANNEL_TAKEAWAY"] }))
        );
        assert_eq!(node(&nodes, SWITCH), None);
        // `qr.enabled` reads as on while the switch is off, so it is set to follow.
        assert_eq!(node(&nodes, "qr"), Some(&json!({ "enabled": false })));
    }
}
