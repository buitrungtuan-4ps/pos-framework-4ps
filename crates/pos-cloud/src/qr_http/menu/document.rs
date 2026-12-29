// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The menu the cloud draws into the guest page's shell
//! ([ADR-0330](../../../../../docs/adr/0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md)
//! decision 2).
//!
//! The menu region as `guest/menu.js` builds it, in the same elements, classes and attributes, from
//! the same [`GuestMenu`] the JSON answer serialises: the heading, the search field, a chip per
//! category (an anchor, so it works before any script runs), each category's heading and each
//! orderable dish with its name, its price or "Sold out", and its Add button. The buttons are drawn
//! `disabled`: the page enables them once the table's own read has answered. Every text is escaped,
//! and the page's words are read from its compiled catalogues by key.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::OnceLock;

use pos_proto::ids::MenuItemId;

use super::money::MoneyStyle;
use super::{GuestItem, GuestMenu};

/// The languages the page has words in, as `LANGUAGES` in `guest/ui.js` lists them.
pub(in crate::qr_http) const PAGE_LANGUAGES: [&str; 3] = ["en", "vi", "ja"];

/// One language's words, parsed once from the page's compiled catalogue.
fn words(language: &str) -> &'static BTreeMap<String, String> {
    static PARSED: [OnceLock<BTreeMap<String, String>>; 3] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let index = PAGE_LANGUAGES
        .iter()
        .position(|known| *known == language)
        .unwrap_or(0);
    let slot = PARSED.get(index).unwrap_or(&PARSED[0]);
    slot.get_or_init(|| {
        serde_json::from_str(crate::qr_http::page::catalogue(index)).unwrap_or_default()
    })
}

/// `key` in `language`, or the key itself, as `t()` in `guest/ui.js` falls back.
fn t(language: &str, key: &'static str) -> &'static str {
    words(language).get(key).map_or(key, String::as_str)
}

/// `text` safe inside an element or a quoted attribute.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The dishes ordered on their own, as `orderable()` in `guest/menu.js` picks them: not an item the
/// menu carries only as an option, nor a member of a non-combo item's group.
fn orderable(menu: &GuestMenu) -> Vec<&GuestItem> {
    let groups: BTreeSet<_> = menu
        .items
        .iter()
        .filter(|item| !item.combo)
        .flat_map(|item| item.modifier_group_ids.iter())
        .collect();
    let modifiers: BTreeSet<MenuItemId> = menu
        .modifier_groups
        .iter()
        .filter(|group| groups.contains(&group.modifier_group_id))
        .flat_map(|group| group.member_menu_item_ids.iter().copied())
        .collect();
    menu.items
        .iter()
        .filter(|item| item.standalone && !modifiers.contains(&item.menu_item_id))
        .collect()
}

/// The menu region's inner markup, in `language`'s words, or `None` where the store publishes no
/// number format or exponent: the page then draws the menu itself.
pub(in crate::qr_http) fn region(menu: &GuestMenu, language: &str) -> Option<String> {
    let style = MoneyStyle::published(menu.number_format.as_ref(), menu.currency_exponent)?;
    let dishes = orderable(menu);
    let mut html = format!("<h1>{}</h1>", escape(t(language, "guest.menu")));
    if dishes.is_empty() {
        let _ = write!(
            html,
            "<p class=\"muted\">{}</p>",
            escape(t(language, "guest.menu_empty"))
        );
        return Some(html);
    }
    // Each category holding a dish, with its dishes; then the dishes under none (`grouped()`).
    let shown: Vec<_> = menu
        .categories
        .iter()
        .map(|category| {
            let items: Vec<_> = dishes
                .iter()
                .filter(|item| item.display_category_id == Some(category.display_category_id))
                .copied()
                .collect();
            (Some(category), items)
        })
        .filter(|(_, items)| !items.is_empty())
        .collect();
    let placed: BTreeSet<_> = shown
        .iter()
        .filter_map(|(category, _)| category.map(|category| category.display_category_id))
        .collect();
    let rest: Vec<_> = dishes
        .iter()
        .filter(|item| {
            !item
                .display_category_id
                .is_some_and(|id| placed.contains(&id))
        })
        .copied()
        .collect();
    let search = escape(t(language, "guest.search"));
    let _ = write!(
        html,
        "<div class=\"find\"><input type=\"search\" data-focus=\"search\" aria-label=\"{search}\" placeholder=\"{search}\">"
    );
    if !shown.is_empty() {
        let _ = write!(
            html,
            "<nav aria-label=\"{}\">",
            escape(t(language, "guest.menu"))
        );
        for (category, _) in &shown {
            if let Some(category) = category {
                let _ = write!(
                    html,
                    "<a data-focus=\"c:{0}\" href=\"#c-{0}\">{1}</a>",
                    category.display_category_id,
                    escape(category.name.as_str())
                );
            }
        }
        html.push_str("</nav>");
    }
    html.push_str("</div>");
    let add = escape(t(language, "guest.add"));
    let sold_out = escape(t(language, "guest.sold_out"));
    for (category, items) in shown.iter().chain(std::iter::once(&(None, rest))) {
        if let Some(category) = category {
            let _ = write!(
                html,
                "<h2 id=\"c-{}\">{}</h2>",
                category.display_category_id,
                escape(category.name.as_str())
            );
        }
        for item in items {
            let name = escape(item.name.as_str());
            let price = if item.available {
                escape(&style.draw(&item.unit_price))
            } else {
                sold_out.clone()
            };
            let _ = write!(
                html,
                "<div class=\"item\" aria-disabled=\"{}\" data-menu-item-id=\"{id}\"><span>{name}</span><span class=\"muted\"></span><span class=\"muted\">{price}</span><button data-focus=\"add:{id}\" aria-label=\"{add}: {name}\" disabled>{add}</button></div>",
                !item.available,
                id = item.menu_item_id,
            );
        }
    }
    let _ = write!(
        html,
        "<p class=\"muted\" role=\"status\" hidden>{}</p>",
        escape(t(language, "guest.no_match"))
    );
    Some(html)
}

/// The page's shell with `region` drawn into its menu section, tagged with the JSON answer's
/// `ETag` and language for the page to compare its own read against (ADR-0330 decisions 5, 6).
pub(in crate::qr_http) fn document(
    shell: &str,
    region: &str,
    page_language: &str,
    menu_language: &str,
    json_tag: &str,
) -> String {
    shell
        .replacen("<html lang=\"en\">", &format!("<html lang=\"{}\">", escape(page_language)), 1)
        .replacen(
            "<title>Menu</title>",
            &format!("<title>{}</title>", escape(t(page_language, "guest.menu"))),
            1,
        )
        .replacen(
            "<section id=\"menu\"></section>",
            &format!(
                "<section id=\"menu\" data-menu-tag=\"{}\" data-menu-language=\"{}\">{region}</section>",
                escape(json_tag),
                escape(menu_language)
            ),
            1,
        )
}

#[cfg(test)]
mod tests;
