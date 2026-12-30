// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a closed-set refusal lists, and the property that keeps it true.
//!
//! `"status must be active or archived"` was written out at eighteen routes. The sentence and the
//! parser were two separate statements of one set, so a third status would have needed eighteen
//! edits and got none of them: eighteen routes would have gone on refusing a value they now
//! accepted, naming a set that no longer existed.
//!
//! [`enum_refusal`] builds the prose from the set it is handed and every caller hands it the enum's
//! own list, so the message is generated. These tests pin that: the prose still reads the way the
//! eighteen hand-written sentences did, and every token any of the four refusals lists is a token
//! its parser actually accepts — which is the half a reviewer cannot check by eye.

use super::{accepted_tokens, entity_status_refusal, parse_config_level, parse_entity_status};
use crate::auth::admin::{AdminRole, AdminStatus};
use crate::config_tree::ConfigLevel;
use crate::registry::EntityStatus;
use axum::http::StatusCode;
use pos_cloud_api::refusal::accepted_list;
use pos_proto::enums::{PaymentMethod, SalesChannel};
use pos_proto::wire_enum::WireEnum as _;

/// Every token the `status` refusal lists is one [`parse_entity_status`] accepts.
#[test]
fn every_status_token_listed_is_one_the_parser_accepts() {
    for status in EntityStatus::ALL {
        assert_eq!(
            parse_entity_status(status.as_str()),
            Some(*status),
            "{} is listed, so it must parse",
            status.as_str()
        );
    }
    assert_eq!(
        parse_entity_status("retired"),
        None,
        "and nothing else does"
    );
}

/// Every token the `level` refusal lists is one [`parse_config_level`] accepts.
#[test]
fn every_level_token_listed_is_one_the_parser_accepts() {
    for level in ConfigLevel::ORDER {
        assert_eq!(
            parse_config_level(level.as_str()),
            Some(level),
            "{} is listed, so it must parse",
            level.as_str()
        );
    }
    assert_eq!(parse_config_level("region"), None, "and nothing else does");
}

/// The two admin enums round-trip their own tokens, which is what the `role` and admin `status`
/// refusals list.
#[test]
fn the_admin_enums_round_trip_the_tokens_their_refusals_list() {
    for role in AdminRole::ALL {
        assert_eq!(AdminRole::from_token(role.as_token()), Some(*role));
    }
    for status in AdminStatus::ALL {
        assert_eq!(AdminStatus::from_token(status.as_token()), Some(*status));
    }
}

/// The prose reads exactly as the hand-written sentences did, at both arities the four fields
/// use — which is what makes generating it a no-op for every existing client.
#[test]
fn the_prose_reads_the_way_the_hand_written_sentences_did() {
    assert_eq!(
        accepted_list(
            &EntityStatus::ALL
                .iter()
                .map(|status| status.as_str())
                .collect::<Vec<_>>()
        ),
        "active or archived",
        "the eighteen `status` routes said this"
    );
    assert_eq!(
        accepted_list(
            &AdminRole::ALL
                .iter()
                .map(|role| role.as_token())
                .collect::<Vec<_>>()
        ),
        "owner, admin, ops, or viewer",
        "the two `role` routes said this"
    );
    assert_eq!(
        accepted_list(
            &AdminStatus::ALL
                .iter()
                .map(|s| s.as_token())
                .collect::<Vec<_>>()
        ),
        "active or suspended"
    );
    assert_eq!(
        accepted_list(
            &ConfigLevel::ORDER
                .iter()
                .map(|l| l.as_str())
                .collect::<Vec<_>>()
        ),
        "tenant, brand, store, or device",
        "reworded from \"one of tenant, brand, store, device\" onto the one shape"
    );
    assert_eq!(
        accepted_list(&["only"]),
        "only",
        "and a one-value set is not a list"
    );
    assert_eq!(
        entity_status_refusal().status(),
        StatusCode::BAD_REQUEST,
        "a closed-set refusal is the caller's fault"
    );
}

/// Every token a `parse_known_tokens` refusal offers is one that same parser accepts, and
/// `UNSPECIFIED` is offered by neither.
///
/// The exclusion is the half worth pinning. `WireEnum::ALL` leads with `UNSPECIFIED`, which
/// exists so an older client can read a newer server's value — it is never a choice a caller
/// makes. Listing it as accepted would invite one, and the parser refuses it, so the refusal
/// would be naming a token that earns the same refusal again.
#[test]
fn unspecified_is_never_offered_as_a_choice() {
    for accepted in [
        accepted_tokens::<SalesChannel>().collect::<Vec<_>>(),
        accepted_tokens::<PaymentMethod>().collect::<Vec<_>>(),
    ] {
        assert!(!accepted.is_empty(), "the set is not empty");
        assert!(
            !accepted.contains(&SalesChannel::UNSPECIFIED.as_wire())
                && !accepted.contains(&PaymentMethod::UNSPECIFIED.as_wire()),
            "got {accepted:?}"
        );
    }
    for token in accepted_tokens::<SalesChannel>() {
        assert_eq!(
            SalesChannel::from_wire(token),
            Some(
                SalesChannel::ALL
                    .iter()
                    .copied()
                    .find(|value| value.as_wire() == token)
                    .expect("the token came from ALL")
            ),
            "{token} is listed, so it must parse"
        );
    }
}
