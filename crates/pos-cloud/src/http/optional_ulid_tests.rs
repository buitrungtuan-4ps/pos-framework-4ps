// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The one rule for an optional id field, pinned so it cannot fork per field again.
//!
//! Seven typed wrappers used to sit on `parse_optional_ulid`, and two of them skipped the trim
//! and the empty filter — so `""` meant "unset" for five fields and "malformed" for two, on the
//! same surface, with nothing in the types to notice. This test is what a re-introduced wrapper
//! has to get past.

use super::parse_optional_ulid;
use crate::catalog::{MenuId, MenuSectionId};
use pos_proto::ids::BrandId;
use pos_proto::ulid::Ulid;

/// A ULID an operator never types, in the Crockford alphabet the parser accepts.
const ID: &str = "01JAAAAAAAAAAAAAAAAAAAAAAA";

#[test]
fn absent_blank_and_whitespace_all_mean_unset() {
    // The three ways a client says "no value": the field is missing, cleared to an empty string
    // (what a select box sends), or whitespace a form left behind. All three are the same
    // answer, because a caller cannot be expected to know which spelling a given field wants.
    for value in [None, Some(""), Some("   "), Some("\t")] {
        assert_eq!(
            parse_optional_ulid(value, BrandId::new),
            Ok(None),
            "{value:?} must read as unset"
        );
    }
}

#[test]
fn a_present_value_must_be_a_ulid_and_is_trimmed() {
    assert_eq!(
        parse_optional_ulid(Some(ID), BrandId::new),
        Ok(Some(BrandId::new(ID.parse::<Ulid>().expect("a ULID")))),
        "a present value parses"
    );
    assert_eq!(
        parse_optional_ulid(Some(&format!("  {ID}  ")), BrandId::new),
        Ok(Some(BrandId::new(ID.parse::<Ulid>().expect("a ULID")))),
        "and surrounding whitespace is not the caller's mistake to pay for"
    );
    // A present-but-malformed value is the caller's error, and stays one: `Err` is what the
    // handlers turn into the `400` that names the field.
    for value in ["not-a-ulid", "01JAAAA", "01JAAAAAAAAAAAAAAAAAAAAAAI"] {
        assert_eq!(
            parse_optional_ulid(Some(value), BrandId::new),
            Err(()),
            "{value:?} must be refused"
        );
    }
}

#[test]
fn the_rule_does_not_depend_on_which_id_type_is_being_parsed() {
    // The two fields that disagreed were `brand_id` on a store and `parent_menu_id` on a menu.
    // They are checked here against a third that always agreed, because the property under test
    // is that the id type is irrelevant — one function, one rule.
    assert_eq!(parse_optional_ulid(Some(""), BrandId::new), Ok(None));
    assert_eq!(parse_optional_ulid(Some(""), MenuId::new), Ok(None));
    assert_eq!(parse_optional_ulid(Some(""), MenuSectionId::new), Ok(None));
    assert_eq!(parse_optional_ulid(Some("nope"), BrandId::new), Err(()));
    assert_eq!(parse_optional_ulid(Some("nope"), MenuId::new), Err(()));
    assert_eq!(
        parse_optional_ulid(Some("nope"), MenuSectionId::new),
        Err(())
    );
}
