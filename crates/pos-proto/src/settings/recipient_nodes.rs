// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for a delivery order's recipient typed at the till
//! ([ADR-0265](../../../../docs/adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md)),
//! apart from `nodes.rs`, which is at its size limit.

use crate::counter::{
    DEFAULT_RECIPIENT_RETENTION_DAYS, DeliveryRecipient, PublishedCounter, RECIPIENT_RETENTION_DAYS,
};
use crate::wire_enum::WireEnum;

use super::{
    Confirm, ConfirmWhen, NEXT_RELEASE, STORE_WIDE, Setting, SettingShape, SettingUnit, choices,
};

/// The `counter` node's delivery recipient (ADR-0265): whether staff may type it, written only with
/// a recorded confirmation (ADR-0169), and how long the store keeps it.
pub(super) fn delivery_recipient_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedCounter::NODE,
            field: "delivery_recipient",
            shape: SettingShape::Choice {
                values: choices::<DeliveryRecipient>(),
                default: PublishedCounter::default().delivery_recipient().as_wire(),
                // ADR-0265, accepted 2026-12-08: no template turns it on; production waits for the
                // owner's DPIA and legal confirmation.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            // A recipient is a person's name, phone and address: personal data, which a store
            // records only once it has confirmed its lawful basis, DPIA and legal review.
            confirm: Some(Confirm {
                when: ConfirmWhen::Value("DELIVERY_RECIPIENT_ON"),
                notice: "settings.item.counter.delivery_recipient.confirm",
            }),
            summary: "Whether staff may type a delivery order's recipient at the till: a name, a \
                      phone and an address, each optional. `DELIVERY_RECIPIENT_OFF`, the default, \
                      asks for none. `DELIVERY_RECIPIENT_ON` keeps them on the store alone, in its \
                      subject store under the order's id, never in an event, a log, a ticket or \
                      the cloud, and masks them `delivery_recipient_retention_days` after they were \
                      first typed. It is written only with a recorded confirmation (ADR-0169), and \
                      a production store turns it on only after the owner confirms the DPIA and the \
                      legal review (ADR-0265).",
        },
        Setting {
            node: PublishedCounter::NODE,
            field: "delivery_recipient_retention_days",
            shape: SettingShape::Int {
                min: i64::from(*RECIPIENT_RETENTION_DAYS.start()),
                max: i64::from(*RECIPIENT_RETENTION_DAYS.end()),
                unit: SettingUnit::Days,
                default: i64::from(DEFAULT_RECIPIENT_RETENTION_DAYS),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How many days the store keeps a delivery recipient typed at the till before \
                      its daily sweep masks it, counted from when it was first typed; an edit does \
                      not extend it. 30 until the store sets its own, a starting value the owner \
                      confirms (ADR-0265).",
        },
    ]
}
