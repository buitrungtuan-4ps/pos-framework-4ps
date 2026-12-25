// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The console's permission catalogue is pos-core's registry (§9).

use pos_cloud::people::{is_known_permission, permission_catalogue};

#[test]
fn permission_catalogue_matches_pos_core_and_validates_ids() {
    let catalogue = permission_catalogue();
    assert!(!catalogue.is_empty(), "the catalogue is non-empty");
    // Every catalogue id is accepted, and something outside it is rejected — the check the routes use
    // so a role template never stores a permission that is not in the pos-core registry (§9).
    for info in &catalogue {
        assert!(is_known_permission(info.id), "{} is known", info.id);
    }
    assert!(is_known_permission("billing.discount.apply"));
    assert!(!is_known_permission("not.a.real.permission"));
}
