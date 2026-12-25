// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for what a guest at a table sees on the QR page
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)),
//! apart from `nodes.rs`, which is at its size limit. The cloud applies every one of them, so every
//! release honours them.

use crate::qr::{
    DEFAULT_GUEST_READS_PER_WINDOW, DEFAULT_MENU_REFRESH_SECS, GUEST_READS_PER_WINDOW,
    MENU_REFRESH_SECS, PublishedQr, SoldOutDisplay,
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
