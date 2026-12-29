// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entry for how long a person who has left keeps their name
//! ([ADR-0362](../../../../docs/adr/0362-what-is-kept-of-a-person-who-has-left.md) decision 3), apart
//! from `nodes.rs`, which is at its size limit.

use crate::archived_people::{ARCHIVED_KEPT_DAYS, PublishedPeople};

use super::{EVERY_RELEASE, Setting, SettingShape, SettingUnit, TENANT_ONLY};

/// The `people` node's `archived_kept_days`.
pub(super) fn people_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedPeople::NODE,
        field: "archived_kept_days",
        shape: SettingShape::Int {
            min: *ARCHIVED_KEPT_DAYS.start(),
            max: *ARCHIVED_KEPT_DAYS.end(),
            unit: SettingUnit::Days,
            // Off: the period is the tenant's and their Data Protection contact's to choose.
            default: 0,
            preset: None,
        },
        // A person may work at every store of the tenant.
        scopes: TENANT_ONLY,
        // The cloud applies it, so the release a store runs does not decide it.
        since: EVERY_RELEASE,
        confirm: None,
        summary: "For how many days after a person is archived the cloud keeps their name and staff \
                  code. `0`, the default, is off: they are kept until the tenant sets a period. Once a \
                  day the cloud masks each person archived for longer, once and for good, in their \
                  record and in the audit entries about them; the id stays, so every report still adds \
                  up. It works from the saved value and does not wait for a publish. Writing it needs \
                  `console.subjects.manage` too. The period, per country, is for legal and HR to \
                  confirm.",
    }]
}
