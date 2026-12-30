// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The update rollout and the ring this device is placed in.

use super::super::session_from_config;
use crate::app::EdgeSession;

/// A `fleet_update` node rolling out 1.4.0 to the fleet ring at 40 %, plus a `device_ota` node
/// placing this device in the fleet at bucket 10 — inside the ramp.
fn document_with_ota() -> serde_json::Value {
    serde_json::json!({
        "fleet_update": {
            "target_version": "1.4.0",
            "min_ring": "fleet",
            "rollout_percent": 40,
            "signing_key_id": "a1a1a1a1a1a1a1a1",
            "revoked_key_ids": ["b2b2b2b2b2b2b2b2"],
        },
        "device_ota": { "ring": "fleet", "canary_bucket": 10 },
    })
}

#[test]
fn the_ota_nodes_deliver_the_rollout_and_this_devices_placement() {
    use pos_core::ota::{
        DeviceState, ReleaseVersion, Ring, RolloutDecision, decide_rollout, parse_signing_key_id,
    };

    // Before this slice the edge read neither node, so both were dark whatever the cloud published.
    let base = EdgeSession::bootstrap();
    assert!(base.fleet_update.is_none(), "no rollout in the bootstrap");
    assert!(base.device_ota.is_none(), "no placement in the bootstrap");

    let rebuilt = session_from_config(&base, &document_with_ota());
    let rollout = rebuilt.fleet_update.as_ref().expect("a rollout arrived");
    assert_eq!(rollout.update.target, ReleaseVersion::new(1, 4, 0));
    assert_eq!(rollout.update.min_ring, Ring::Fleet);
    assert_eq!(rollout.update.fleet_rollout_percent, 40);
    assert!(!rollout.update.halted);
    assert_eq!(
        rollout.revoked_keys,
        vec![parse_signing_key_id("b2b2b2b2b2b2b2b2").expect("a key id")],
        "the retired key travels with the rollout it constrains"
    );
    let placement = rebuilt.device_ota.expect("a placement arrived");
    assert_eq!(placement.ring, Ring::Fleet);
    assert_eq!(placement.canary_bucket, 10);

    // The delivered values are the real domain inputs: `decide_rollout` weighs this device against
    // this rollout and says install — bucket 10 is inside a 40 % ramp — which proves the
    // wire→session→decision path, not just that two fields deserialize.
    let device = DeviceState {
        current: ReleaseVersion::new(1, 3, 0),
        ring: placement.ring,
        canary_bucket: placement.canary_bucket,
        last_self_test: None,
    };
    assert_eq!(
        decide_rollout(&device, &rollout.update, &rollout.revoked_keys),
        RolloutDecision::Install
    );

    // And the halt lever the console pulls arrives the same way, outranking eligibility.
    let mut halted = document_with_ota();
    halted["fleet_update"]["halted"] = serde_json::json!(true);
    let paused = session_from_config(&base, &halted);
    let paused_rollout = paused.fleet_update.as_ref().expect("a rollout arrived");
    assert_eq!(
        decide_rollout(
            &device,
            &paused_rollout.update,
            &paused_rollout.revoked_keys
        ),
        RolloutDecision::Halt
    );
}

#[test]
fn an_absent_or_invalid_ota_node_leaves_the_rollout_and_placement_untouched() {
    use pos_core::ota::{ReleaseVersion, Ring};

    let seeded = session_from_config(&EdgeSession::bootstrap(), &document_with_ota());

    // A publish carrying neither node leaves both — a device that lost its rollout or its
    // placement would stop being eligible for anything, so one bad publish would strand the fleet
    // off security fixes. Never-blank matters more here than anywhere else in this function.
    let no_node = session_from_config(&seeded, &serde_json::json!({ "other": true }));
    assert_eq!(
        no_node
            .fleet_update
            .as_ref()
            .map(|rollout| rollout.update.target),
        Some(ReleaseVersion::new(1, 4, 0))
    );
    assert_eq!(
        no_node.device_ota.map(|placement| placement.ring),
        Some(Ring::Fleet)
    );

    // Nodes that parse as JSON but fail `validate` (a ring that names no ring, a percent above
    // 100) are refused at the domain boundary and leave the previous values, not half of them.
    let invalid = session_from_config(
        &seeded,
        &serde_json::json!({
            "fleet_update": {
                "target_version": "1.9.0",
                "min_ring": "everyone",
                "rollout_percent": 250,
                "signing_key_id": "a1a1a1a1a1a1a1a1",
            },
            "device_ota": { "ring": "fleet", "canary_bucket": 200 },
        }),
    );
    assert_eq!(
        invalid
            .fleet_update
            .as_ref()
            .map(|rollout| rollout.update.target),
        Some(ReleaseVersion::new(1, 4, 0)),
        "an invalid rollout does not become the rollout"
    );
    assert_eq!(
        invalid.device_ota.map(|placement| placement.canary_bucket),
        Some(10),
        "an out-of-range bucket does not become the placement"
    );

    // Nodes that are not even the right JSON shape are ignored the same way, not fatal.
    let malformed = session_from_config(
        &seeded,
        &serde_json::json!({ "fleet_update": "nope", "device_ota": 7 }),
    );
    assert!(malformed.fleet_update.is_some());
    assert!(malformed.device_ota.is_some());
}
