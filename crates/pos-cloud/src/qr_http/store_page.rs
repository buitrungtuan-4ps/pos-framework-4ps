// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /qr/s/{store_ref}/`: the guest page with the store's public menu already drawn in it
//! ([ADR-0330](../../../../docs/adr/0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md)).
//!
//! The address names a store, signed (`{tenant}.{store}.{tag}`, [`crate::qr::mint_store_ref`]),
//! and no table: the table's token stays in the fragment, which no request carries, and the page
//! still reads `GET /v1/qr/menu` with it for everything about the table. The reference is checked
//! before anything is read, so a made-up address costs one MAC.
//!
//! The menu is drawn only where a table's read would be let through the store's guardrails (QR
//! ordering on, the store online, within its hours) and the store publishes how it writes money.
//! Anything else, a bad reference included, answers the plain shell, and the page draws the menu
//! itself as it does at `/qr/`.
//!
//! The document is built once per [`PageKey`]: the [`MenuKey`] the JSON answer is cached under, with
//! the language reduced to one the page or the store names, and the page's own language. It carries
//! the JSON answer's tag, so a page whose own read answers the same tag repaints nothing.

use std::collections::BTreeSet;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use serde::Deserialize;

use pos_ports::order_in::OrderIn;
use pos_proto::determinism::ClockSource;

use super::cache::{Built, MenuKey, PageKey};
use super::menu::document::{document, region};
use super::menu::{guest_menu, well_formed};
use super::{QrState, page, qr_config_from};
use crate::config_tree::ConfigTreeStore;
use crate::published_nodes::document as whole_document;

/// The address's query: the language only, which is no secret.
#[derive(Debug, Deserialize)]
pub(super) struct PageQuery {
    #[serde(default)]
    lang: Option<String>,
}

/// The language asked for, as `guest/app.js` reads `navigator.language`: `lang` when well formed,
/// else the first tag of `Accept-Language`.
fn asked(query: Option<&str>, headers: &HeaderMap) -> Option<String> {
    query
        .filter(|tag| well_formed(tag))
        .map(str::to_owned)
        .or_else(|| {
            let first = headers
                .get(header::ACCEPT_LANGUAGE)?
                .to_str()
                .ok()?
                .split(',')
                .next()?
                .split(';')
                .next()?
                .trim();
            well_formed(first).then(|| first.to_owned())
        })
}

/// The page's words for `tag`, as `start()` in `guest/app.js` picks them: the tag's base where the
/// page has words in it, else English.
fn words_for(tag: Option<&str>) -> &'static str {
    let base = tag
        .and_then(|tag| tag.split('-').next())
        .unwrap_or_default();
    page::languages()
        .find(|known| *known == base)
        .unwrap_or("en")
}

/// `tag` reduced to a language the page or the store names (the tag itself, else its base), or
/// `None` for the store's own, so the cache holds a few documents per store and not one per tag a
/// browser may send.
fn reduced(tag: Option<&str>, store_language: Option<&str>) -> Option<String> {
    let tag = tag?;
    let named = |candidate: &str| {
        page::languages().any(|known| known == candidate) || store_language == Some(candidate)
    };
    let base = tag.split('-').next().unwrap_or_default();
    [tag, base]
        .into_iter()
        .find(|candidate| named(candidate))
        .map(str::to_owned)
}

/// `GET /qr/s/{store_ref}/?lang=…`.
pub(super) async fn read_store_page<X, T, C>(
    State(state): State<QrState<X, T, C>>,
    Path(store_ref): Path<String>,
    headers: HeaderMap,
    Query(query): Query<PageQuery>,
) -> Response
where
    X: OrderIn + Clone + Send + Sync + 'static,
    T: ConfigTreeStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let Some((tenant, store)) = state.verify_store(&store_ref) else {
        return page::shell(&headers);
    };
    let read = state.published.read(&state.config_trees, tenant, store);
    let Some(published) = read.await else {
        return page::shell(&headers);
    };
    let now = state.clock.now();
    let config = qr_config_from(&published.nodes);
    if !config.enabled
        || !state
            .services
            .reachable(&config, tenant, store, now.as_milliseconds_since_epoch())
            .await
        || !config.within_business_hours(now.as_milliseconds_since_epoch())
    {
        return page::shell(&headers);
    }
    // As the JSON answer reads it: a set that cannot be read leaves the menu as published.
    let sold_out = state
        .services
        .sold_out
        .sold_out(tenant, store)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(store = %store, %error, "the till's sold-out set could not be read");
            BTreeSet::new()
        });
    let tag = asked(query.lang.as_deref(), &headers);
    let words = words_for(tag.as_deref());
    let store_language = published
        .nodes
        .get("locale")
        .and_then(|locale| locale.get("display_language"))
        .and_then(serde_json::Value::as_str);
    let language = reduced(tag.as_deref(), store_language);
    let key = |version| MenuKey {
        tenant,
        store,
        version,
        language: language.clone(),
        sold_out: sold_out.iter().copied().collect(),
        minute: now.as_milliseconds_since_epoch().div_euclid(60_000),
    };
    let held = PageKey {
        menu: key(published.version),
        words,
    };
    if let Some(drawn) = state.page_cache.get(&held) {
        return answered(&headers, &drawn);
    }
    // The whole document is read only to draw, and what is drawn is held under the version it is.
    let read = whole_document(&state.config_trees, tenant, store).await;
    let Some((version, effective)) = read else {
        return page::shell(&headers);
    };
    let key = key(version);
    let build = || guest_menu(&effective, language.as_deref(), now, &sold_out);
    let mut made = None;
    let json = state.menu_cache.get_or_build(key.clone(), || {
        let menu = build();
        let body = serde_json::to_vec(&menu).unwrap_or_default();
        made = Some(menu);
        Built::new(body)
    });
    let drawn = state
        .page_cache
        .get_or_build(PageKey { menu: key, words }, || {
            let menu = made.take().unwrap_or_else(build);
            // An empty body marks a menu the cloud does not draw; it is answered with the shell.
            region(&menu, words).map_or_else(
                || Built::new(Vec::new()),
                |region| {
                    Built::new(
                        document(page::index(), &region, words, &menu.language, &json.tag)
                            .into_bytes(),
                    )
                },
            )
        });
    answered(&headers, &drawn)
}

/// The drawn page, or the shell for a menu the cloud does not draw.
fn answered(headers: &HeaderMap, drawn: &Built) -> Response {
    if drawn.body.is_empty() {
        return page::shell(headers);
    }
    page::drawn(headers, drawn)
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};

    use super::{asked, reduced, words_for};

    fn accepting(value: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_LANGUAGE, HeaderValue::from_static(value));
        headers
    }

    /// ADR-0330 decision 4: `lang`, else `Accept-Language`'s first tag, else the store's; the
    /// page's words from the tag's base, as `guest/app.js` picks them.
    #[test]
    fn the_language_is_chosen_as_the_page_chooses_it() {
        let headers = accepting("vi-VN,vi;q=0.9,en;q=0.8");
        assert_eq!(asked(None, &headers).as_deref(), Some("vi-VN"));
        assert_eq!(asked(Some("ja"), &headers).as_deref(), Some("ja"));
        assert_eq!(asked(Some("<x>"), &headers).as_deref(), Some("vi-VN"));
        assert_eq!(asked(None, &accepting("*")), None);
        assert_eq!(asked(None, &HeaderMap::new()), None);
        assert_eq!(words_for(Some("vi-VN")), "vi");
        assert_eq!(words_for(Some("fr-FR")), "en");
        assert_eq!(words_for(None), "en");
    }

    #[test]
    fn a_tag_is_reduced_to_one_the_page_or_the_store_names() {
        assert_eq!(reduced(Some("vi-VN"), None).as_deref(), Some("vi"));
        assert_eq!(reduced(Some("ja"), None).as_deref(), Some("ja"));
        assert_eq!(reduced(Some("ko-KR"), Some("ko")).as_deref(), Some("ko"));
        assert_eq!(
            reduced(Some("ko-KR"), Some("ko-KR")).as_deref(),
            Some("ko-KR")
        );
        assert_eq!(reduced(Some("fr-FR"), Some("vi")), None);
        assert_eq!(reduced(None, Some("vi")), None);
    }
}
