// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `menu_screen` node
//! ([ADR-0312](../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
//! decision 3): the display category the order screen opens on, and the one drawn as a row of
//! favourites above the tabs.
//!
//! Both name catalog data, a display category of the `layout` node, so they are settings rather
//! than properties of the package's screen, whose properties are literals. Which categories exist,
//! their order and what each holds are the layout's; how the screen is drawn is the package's.

use serde::{Deserialize, Serialize};

use crate::ids::DisplayCategoryId;
use crate::ulid::Ulid;

/// The `menu_screen` node.
///
/// No `deny_unknown_fields`, as for every published node. A value that is not a ULID reads as
/// absent, which is no choice: the first tab, and no favourites row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedMenuScreen {
    /// The top-level display category the order screen opens on. Read it through
    /// [`Self::default_category_id`].
    #[serde(
        default,
        deserialize_with = "category",
        skip_serializing_if = "Option::is_none"
    )]
    pub default_category_id: Option<DisplayCategoryId>,
    /// The display category whose buttons are drawn as a row above the tabs on every tab, and which
    /// is then not offered as a tab itself. Read it through [`Self::favourites_category_id`].
    #[serde(
        default,
        deserialize_with = "category",
        skip_serializing_if = "Option::is_none"
    )]
    pub favourites_category_id: Option<DisplayCategoryId>,
}

impl PublishedMenuScreen {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "menu_screen";

    /// The category the screen opens on, or `None` for the first tab. Whether the store's plan
    /// holds it is the reader's to check: one it does not hold reads as none.
    #[must_use]
    pub const fn default_category_id(&self) -> Option<DisplayCategoryId> {
        self.default_category_id
    }

    /// The favourites category, or `None` for no favourites row.
    #[must_use]
    pub const fn favourites_category_id(&self) -> Option<DisplayCategoryId> {
        self.favourites_category_id
    }
}

fn category<'de, D>(deserializer: D) -> Result<Option<DisplayCategoryId>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(serde_json::Value::deserialize(deserializer)?
        .as_str()
        .and_then(|text| text.parse::<Ulid>().ok())
        .map(DisplayCategoryId::new))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01J0000000000000000000000A";

    #[test]
    fn a_category_that_is_not_an_identifier_reads_as_none() {
        for (text, expected) in [
            ("{}", None),
            (r#"{ "default_category_id": null }"#, None),
            (r#"{ "default_category_id": "pizza" }"#, None),
            (r#"{ "default_category_id": 7 }"#, None),
            (
                r#"{ "default_category_id": "01J0000000000000000000000A" }"#,
                ID.parse::<Ulid>().ok().map(DisplayCategoryId::new),
            ),
        ] {
            let node: PublishedMenuScreen = serde_json::from_str(text).unwrap_or_default();
            assert_eq!(node.default_category_id(), expected, "{text}");
            assert_eq!(node.favourites_category_id(), None, "{text}");
        }
    }

    #[test]
    fn an_empty_node_writes_nothing() {
        assert_eq!(
            serde_json::to_string(&PublishedMenuScreen::default()).unwrap_or_default(),
            "{}"
        );
    }
}
