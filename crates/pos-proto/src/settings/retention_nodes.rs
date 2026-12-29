// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entry for how long a store keeps its events
//! ([ADR-0374](../../../../docs/adr/0374-event-retention-is-a-setting-of-the-register.md)), apart from
//! `nodes.rs`, which is at its size limit.

use crate::retention::{DEFAULT_EVENT_LOG_DAYS, EVENT_LOG_DAYS, PublishedRetention};

use super::{
    Confirm, ConfirmWhen, EVERY_RELEASE, STORE_WIDE, Setting, SettingShape, SettingUnit,
};

/// The `retention` node's `event_log_days`.
pub(super) fn retention_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedRetention::NODE,
        field: "event_log_days",
        shape: SettingShape::Int {
            min: i64::from(*EVENT_LOG_DAYS.start()),
            max: i64::from(*EVENT_LOG_DAYS.end()),
            unit: SettingUnit::Days,
            default: i64::from(DEFAULT_EVENT_LOG_DAYS),
            preset: None,
        },
        scopes: STORE_WIDE,
        since: EVERY_RELEASE,
        confirm: Some(Confirm {
            when: ConfirmWhen::Lowered,
            notice: "settings.item.retention.event_log_days.confirm",
        }),
        summary: "For how many days a store's own server keeps an event after it has reached the \
                  cloud, from 30 to 3650. Lowering it lets each store delete older events at its next \
                  hourly sweep, which cannot be undone there, so it is written only with its notice \
                  confirmed. The cloud keeps those events. If the cloud loses its data, no more than \
                  this comes back from the stores. Events carry the ids of staff and of subjects: the \
                  figure is for the tenant's Data Protection contact to give.",
    }]
}
