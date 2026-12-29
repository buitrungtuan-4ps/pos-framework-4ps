// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for what a guest at a table sees on the QR page
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md),
//! [ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)),
//! apart from `nodes.rs`, which is at its size limit. The cloud applies every one of them, so every
//! release honours them.

use crate::qr::{
    DEFAULT_GUEST_READS_PER_WINDOW, DEFAULT_MENU_REFRESH_SECS, DEFAULT_OFFLINE_AFTER_SECS,
    DEFAULT_QUEUED_ORDER_EXPIRY_SECS, DEFAULT_STATUS_POLL_SECS, DEFAULT_STATUS_STREAM_IDLE_SECS,
    DEFAULT_STATUS_STREAMS_PER_STORE, GUEST_READS_PER_WINDOW, LAST_MINUTE_OF_DAY,
    MENU_REFRESH_SECS, OFFLINE_AFTER_SECS, PublishedQr, QUEUED_ORDER_EXPIRY_SECS, STATUS_POLL_SECS,
    STATUS_STREAM_IDLE_SECS, STATUS_STREAMS_PER_STORE, SoldOutDisplay,
};
use crate::wire_enum::WireEnum;

use super::{EVERY_RELEASE, STORE_WIDE, Setting, SettingShape, SettingUnit, choices};

/// A whole-number setting on the `qr` node that the cloud applies.
fn qr_int(
    field: &'static str,
    range: &core::ops::RangeInclusive<u32>,
    unit: SettingUnit,
    default: u32,
    summary: &'static str,
) -> Setting {
    Setting {
        node: PublishedQr::NODE,
        field,
        shape: SettingShape::Int {
            min: i64::from(*range.start()),
            max: i64::from(*range.end()),
            unit,
            default: i64::from(default),
            preset: None,
        },
        scopes: STORE_WIDE,
        since: EVERY_RELEASE,
        confirm: None,
        summary,
    }
}

/// The hours the store takes QR orders in
/// ([ADR-0369](../../../../docs/adr/0369-the-qr-ordering-hours-are-minutes-in-the-stores-time-zone.md)).
pub(super) fn ordering_hours_settings() -> Vec<Setting> {
    let minute = |field, summary| {
        let day = 0..=u32::from(LAST_MINUTE_OF_DAY);
        qr_int(field, &day, SettingUnit::Minutes, 0, summary)
    };
    vec![
        minute(
            "open_from_minute",
            "The minute after the store's local midnight from which guests may order by QR: 630 \
             is 10:30. The hours run to `open_until_minute`, wrap past midnight when they start \
             later than they end, and are always open when the two are equal, as both are by \
             default.",
        ),
        minute(
            "open_until_minute",
            "The minute after the store's local midnight at which guests may no longer order by \
             QR: 1320 is 22:00. Outside the hours the guest page says the restaurant is closed.",
        ),
    ]
}

/// The `qr` node's guest-menu settings (ADR-0316 decisions 2, 4 and 5).
pub(super) fn guest_menu_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedQr::NODE,
            field: "sold_out_display",
            shape: SettingShape::Choice {
                values: choices::<SoldOutDisplay>(),
                default: PublishedQr::default().sold_out_display().as_wire(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: EVERY_RELEASE,
            confirm: None,
            summary: "How the guest's QR menu shows a dish the store cannot sell now: 86'd in the \
                      published menu, sold out at the till, or outside its sale window. \
                      `SOLD_OUT_DISPLAY_SHOW` lists it greyed and marked sold out, as before. \
                      `SOLD_OUT_DISPLAY_HIDE` leaves it off the menu until it can be sold again. \
                      The till still refuses a sold-out dish on send either way.",
        },
        qr_int(
            "menu_refresh_secs",
            &MENU_REFRESH_SECS,
            SettingUnit::Seconds,
            DEFAULT_MENU_REFRESH_SECS,
            "How often an open guest QR page re-reads its menu, so a dish sold out at the till \
             greys out or disappears without a reload. An unchanged menu costs a `304` with no \
             body. `0` re-reads only when the page is shown again or a send is refused.",
        ),
        qr_int(
            "guest_reads_per_window",
            &GUEST_READS_PER_WINDOW,
            SettingUnit::Count,
            DEFAULT_GUEST_READS_PER_WINDOW,
            "How many reads one table's guest pages may make in `rate_window_secs`: menu reads \
             and order-status reads, counted apart from `per_table_limit`, which counts orders. \
             A read past it is refused until the window moves on.",
        ),
    ]
}

/// The `qr` node's setting for a store that is out of contact (ADR-0348 decision 1).
pub(super) fn silent_store_settings() -> Vec<Setting> {
    vec![
        qr_int(
            "offline_after_secs",
            &(0..=*OFFLINE_AFTER_SECS.end()),
            SettingUnit::Seconds,
            DEFAULT_OFFLINE_AFTER_SECS,
            "How long the store server may be out of contact with the cloud before a guest's QR order, \
         and the QR menu, are refused, so the guest asks a member of staff instead of waiting for an \
         order nobody has. `0` never refuses for silence. From `1` to `89`, less than a heartbeat \
         and a half, reads as the default. Marketplace orders are not affected.",
        ),
        qr_int(
            "queued_order_expiry_secs",
            &(0..=*QUEUED_ORDER_EXPIRY_SECS.end()),
            SettingUnit::Seconds,
            DEFAULT_QUEUED_ORDER_EXPIRY_SECS,
            "How long a guest's QR order waits in the cloud to be handed to the store server. Past it \
             the order is refused, the guest is told to order with staff, and the kitchen never sees \
             it. `0` lets it wait for as long as the store is away. From `1` to `9` reads as the \
             default. Marketplace orders are not affected.",
        ),
    ]
}

/// The `qr` node's guest order status settings (ADR-0317 decisions 3 to 5).
pub(super) fn guest_status_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedQr::NODE,
            field: "status_shows_reason",
            shape: SettingShape::Bool {
                default: PublishedQr::default().status_shows_reason(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: EVERY_RELEASE,
            confirm: None,
            summary: "Whether a guest whose QR order staff refused reads the reason's name, in \
                      their language, from the store's reason list. Off, the page says only that \
                      the order was refused and to ask a member of staff. No person's name or \
                      note is ever shown.",
        },
        qr_int(
            "status_poll_secs",
            &STATUS_POLL_SECS,
            SettingUnit::Seconds,
            DEFAULT_STATUS_POLL_SECS,
            "How often the cloud re-reads a guest order's status for an open status stream, and \
             how often the guest page reads it where it has no stream. Lower is quicker to show \
             a change and costs more reads.",
        ),
        qr_int(
            "status_stream_idle_secs",
            &STATUS_STREAM_IDLE_SECS,
            SettingUnit::Seconds,
            DEFAULT_STATUS_STREAM_IDLE_SECS,
            "How long a guest's order status stream stays open with no change before the cloud \
             closes it; the page then reads the status every `status_poll_secs` instead.",
        ),
        qr_int(
            "status_streams_per_store",
            &STATUS_STREAMS_PER_STORE,
            SettingUnit::Count,
            DEFAULT_STATUS_STREAMS_PER_STORE,
            "How many order status streams one cloud replica holds open for this store's guests. \
             Past it a guest's page reads the status every `status_poll_secs` instead. The \
             deployment's `[guest_qr] status_streams_max` caps every store together.",
        ),
    ]
}
