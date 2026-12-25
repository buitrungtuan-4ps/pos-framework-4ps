// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for the `menu_screen` node
//! ([ADR-0312](../../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
//! decision 3), apart from `nodes.rs`, which is at its size limit.

use crate::menu_screen::PublishedMenuScreen;

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape};

/// The opening category and the favourites category, in the register's order.
pub(super) fn menu_screen_settings() -> Vec<Setting> {
    let category = |field: &'static str, summary: &'static str| Setting {
        node: PublishedMenuScreen::NODE,
        field,
        shape: SettingShape::DisplayCategory,
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary,
    };
    vec![
        category(
            "default_category_id",
            "The top-level display category the order screen opens on. None, the default, opens \
             on the first tab, as before. A category the store's layout does not hold, or one \
             with nothing left to sell, reads as none.",
        ),
        category(
            "favourites_category_id",
            "A top-level display category whose dishes the order screen draws as a row above the tabs, on \
             every tab, in the layout's order; it is then not offered as a tab itself. None, the \
             default, draws no favourites row. A package's `menu_buttons` node may switch the row \
             off on a device class (`favourites`).",
        ),
    ]
}
