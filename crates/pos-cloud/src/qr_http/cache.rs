// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest's answers are revalidated rather than rebuilt
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
//! decisions 3 and 6).
//!
//! Every answer carries a strong `ETag` over its exact bytes and `Cache-Control: private,
//! no-cache`, so a browser asks again each time and a matching `If-None-Match` is answered `304`
//! with no body. A built menu is kept in [`MenuCache`] under everything its body depends on — the
//! store, its published configuration version, the till's sold-out set, the language and the
//! minute (the sale windows) — so a read whose key is held builds nothing. Each replica has its own
//! cache, which is correct because the key carries all of it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use pos_proto::ids::{ConfigVersionId, MenuItemId, StoreId, TenantId};

/// What the guest's answers are cached as by a browser: kept, and asked again before each use.
pub(super) const REVALIDATE: &str = "private, no-cache";

/// The default number of built menus a replica keeps (`qr_menu_cache_entries`).
pub const DEFAULT_MENU_CACHE_ENTRIES: usize = 1_024;

/// A strong entity tag over `body`: the first 16 bytes of its SHA-256, in hex and quotes.
#[must_use]
pub(super) fn entity_tag(body: &[u8]) -> String {
    use core::fmt::Write as _;
    let digest = Sha256::digest(body);
    let mut tag = String::with_capacity(34);
    tag.push('"');
    for byte in digest.iter().take(16) {
        // Writing to a `String` cannot fail.
        let _ = write!(tag, "{byte:02x}");
    }
    tag.push('"');
    tag
}

/// Whether the request's `If-None-Match` names `tag` (or `*`), so a `304` answers it.
#[must_use]
pub(super) fn still_fresh(headers: &HeaderMap, tag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|candidate| candidate.trim().trim_start_matches("W/"))
        .any(|candidate| candidate == tag || candidate == "*")
}

/// A built answer: its bytes and their tag.
#[derive(Debug)]
pub(crate) struct Built {
    /// The JSON body.
    pub(crate) body: Bytes,
    /// Its strong entity tag.
    pub(crate) tag: String,
}

impl Built {
    /// Tags `body`.
    #[must_use]
    pub(crate) fn new(body: Vec<u8>) -> Self {
        let tag = entity_tag(&body);
        Self {
            body: Bytes::from(body),
            tag,
        }
    }

    /// The answer to a request carrying `headers`: `304` when it already holds these bytes, else
    /// `200` with them. Both carry the tag and [`REVALIDATE`].
    pub(crate) fn respond(&self, headers: &HeaderMap, content_type: &'static str) -> Response {
        let tag = HeaderValue::from_str(&self.tag).ok();
        let mut response = if still_fresh(headers, &self.tag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            (
                [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
                self.body.clone(),
            )
                .into_response()
        };
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(REVALIDATE));
        if let Some(tag) = tag {
            headers.insert(header::ETAG, tag);
        }
        response
    }
}

/// Everything a built menu's body depends on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MenuKey {
    pub(crate) tenant: TenantId,
    pub(crate) store: StoreId,
    /// The store's published configuration version.
    pub(crate) version: ConfigVersionId,
    /// The language asked for, when it is well formed (anything else reads as the store's).
    pub(crate) language: Option<String>,
    /// What the store's till has sold out, sorted.
    pub(crate) sold_out: Vec<MenuItemId>,
    /// The minute since the epoch, for the sale windows.
    pub(crate) minute: i64,
}

/// Everything a drawn guest document depends on: the menu it draws and the page's language
/// ([ADR-0330](../../../../docs/adr/0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md)
/// decision 5).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PageKey {
    pub(crate) menu: MenuKey,
    /// One of the page's languages (`en`, `vi`, `ja`).
    pub(crate) words: &'static str,
}

/// The answers held, and their keys oldest first.
type Held<K> = (HashMap<K, Arc<Built>>, VecDeque<K>);

/// Built answers, at most `capacity`, the oldest going first: menus under a [`MenuKey`], drawn
/// documents under a [`PageKey`].
#[derive(Debug)]
pub(crate) struct MenuCache<K = MenuKey> {
    capacity: usize,
    held: Mutex<Held<K>>,
}

impl<K: Clone + Eq + core::hash::Hash> MenuCache<K> {
    /// A cache of at most `capacity` menus; `0` keeps none.
    #[must_use]
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            held: Mutex::new((HashMap::new(), VecDeque::new())),
        }
    }

    /// The menu held for `key`.
    pub(crate) fn get(&self, key: &K) -> Option<Arc<Built>> {
        self.held.lock().ok()?.0.get(key).cloned()
    }

    /// The menu held for `key`, or the one `build` makes, which is then held.
    pub(crate) fn get_or_build(&self, key: K, make: impl FnOnce() -> Built) -> Arc<Built> {
        if let Some(found) = self.get(&key) {
            return found;
        }
        let fresh = Arc::new(make());
        if self.capacity > 0
            && let Ok(mut held) = self.held.lock()
        {
            let (map, order) = &mut *held;
            if map.insert(key.clone(), Arc::clone(&fresh)).is_none() {
                order.push_back(key);
            }
            while map.len() > self.capacity {
                let Some(oldest) = order.pop_front() else {
                    break;
                };
                map.remove(&oldest);
            }
        }
        fresh
    }

    /// How many menus are held.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.held.lock().map_or(0, |held| held.0.len())
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
    use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
    use pos_proto::ulid::Ulid;

    use super::{Built, MenuCache, MenuKey, still_fresh};

    fn key(minute: i64) -> MenuKey {
        MenuKey {
            tenant: TenantId::new(Ulid::from_u128(1)),
            store: StoreId::new(Ulid::from_u128(2)),
            version: ConfigVersionId::new(Ulid::from_u128(3)),
            language: Some("en".to_owned()),
            sold_out: Vec::new(),
            minute,
        }
    }

    #[test]
    fn a_matching_tag_is_answered_with_no_body() {
        let built = Built::new(b"{\"items\":[]}".to_vec());
        let mut headers = HeaderMap::new();
        assert_eq!(
            built.respond(&headers, "application/json").status(),
            StatusCode::OK
        );
        headers.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_str(&format!("\"other\", W/{}", built.tag)).expect("a header"),
        );
        let response = built.respond(&headers, "application/json");
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(response.headers()[header::ETAG], built.tag.as_str());
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-cache"
        );
        let mut other = HeaderMap::new();
        other.insert(header::IF_NONE_MATCH, HeaderValue::from_static("\"nope\""));
        assert!(!still_fresh(&other, &built.tag));
    }

    #[test]
    fn a_held_key_builds_nothing_and_the_oldest_goes_first() {
        let cache = MenuCache::new(2);
        let first = cache.get_or_build(key(1), || Built::new(b"1".to_vec()));
        let again = cache.get_or_build(key(1), unreachable_build);
        assert_eq!(first.tag, again.tag);
        cache.get_or_build(key(2), || Built::new(b"2".to_vec()));
        cache.get_or_build(key(3), || Built::new(b"3".to_vec()));
        assert_eq!(cache.len(), 2);
        let rebuilt = cache.get_or_build(key(1), || Built::new(b"1 again".to_vec()));
        assert_ne!(rebuilt.tag, first.tag, "the oldest was let go");
        assert_eq!(
            MenuCache::new(0)
                .get_or_build(key(1), || Built::new(Vec::new()))
                .body
                .len(),
            0
        );
    }

    /// A build that must not run: the key was held.
    fn unreachable_build() -> Built {
        Built::new(b"built again".to_vec())
    }
}
