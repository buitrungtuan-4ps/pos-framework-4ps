// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest page at `/qr/`
//! ([ADR-0224](../../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 2).
//!
//! A small front end in the repository's `guest/`, compiled into the binary and served as it is: an
//! HTML shell, its scripts (one ES module per region and the few they share, ADR-0324 decision 1),
//! one stylesheet and its strings in each of [`LANGUAGES`]. One script is not in `guest/`:
//! `money.js`, the integer money formatter the till and the console share, compiled in from
//! `packages/shared/format/` and served beside the others as it is, so the page imports it as
//! `./money.js` with no build step (ADR-0322 decision 4, ADR-0324 decision 4). It reads the menu
//! from `GET /v1/qr/menu` and sends through `POST /v1/qr/orders`, with the table's token from the
//! address's fragment, which no request carries. It asks for nothing personal.
//!
//! Every answer carries a content security policy that allows only this origin's own script,
//! style and requests, and no framing, and a referrer policy that sends nothing on, so the page
//! runs no script but its own. Its security review is phase 9's.
//!
//! Each file carries a strong `ETag` over its compiled bytes and `Cache-Control: no-cache`, so a
//! browser keeps it, asks again, and a repeat scan costs a `304` per file
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
//! decision 6).

use std::collections::BTreeMap;
use std::sync::{LazyLock, OnceLock};

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::cache::{entity_tag, still_fresh};

/// The page's shell, as written: [`index`] is what is served.
const INDEX: &str = include_str!("../../../../guest/index.html");
/// The page's scripts, each served at `/qr/<name>`: the entry, the store and what the regions
/// share, then one module per region, then the shared money formatter.
const SCRIPTS: [(&str, &str); 8] = [
    ("app.js", include_str!("../../../../guest/app.js")),
    ("store.js", include_str!("../../../../guest/store.js")),
    ("ui.js", include_str!("../../../../guest/ui.js")),
    ("lang.js", include_str!("../../../../guest/lang.js")),
    ("menu.js", include_str!("../../../../guest/menu.js")),
    ("cart.js", include_str!("../../../../guest/cart.js")),
    ("status.js", include_str!("../../../../guest/status.js")),
    (
        "money.js",
        include_str!("../../../../packages/shared/format/money.js"),
    ),
];
const STYLE: &str = include_str!("../../../../guest/style.css");

/// A language the page has words in: its tag, its catalogue as served, and its words, parsed once.
struct Language {
    tag: &'static str,
    file: PageFile,
    words: OnceLock<BTreeMap<String, String>>,
}

/// One [`Language`] per tag, its catalogue compiled in from `guest/i18n/<tag>.json`.
macro_rules! languages {
    [$($tag:literal),+ $(,)?] => {
        vec![$(Language {
            tag: $tag,
            file: PageFile::new(
                "application/json",
                include_str!(concat!("../../../../guest/i18n/", $tag, ".json")),
            ),
            words: OnceLock::new(),
        }),+]
    };
}

/// The languages the page has words in, in the order of the register
/// (`packages/shared/i18n/languages.json`), which `cargo xtask i18n` holds it to. The page is told of
/// them by its shell, so a new language is its catalogue and one tag here.
static LANGUAGES: LazyLock<Vec<Language>> = LazyLock::new(|| languages!["en", "vi", "ja"]);

/// The tags of the languages the page has words in.
pub(super) fn languages() -> impl Iterator<Item = &'static str> {
    LANGUAGES.iter().map(|language| language.tag)
}

/// The page's words in `tag`, or in English where it has none.
pub(super) fn words(tag: &str) -> &'static BTreeMap<String, String> {
    static NONE: BTreeMap<String, String> = BTreeMap::new();
    LANGUAGES
        .iter()
        .find(|language| language.tag == tag)
        .or(LANGUAGES.first())
        .map_or(&NONE, |language| {
            language
                .words
                .get_or_init(|| serde_json::from_str(language.file.body).unwrap_or_default())
        })
}

/// The shell as served: with the languages the page has words in written into it.
pub(super) fn index() -> &'static str {
    static SHELL: LazyLock<String> = LazyLock::new(|| {
        let tags = languages().collect::<Vec<_>>().join(" ");
        INDEX.replacen(
            "data-languages=\"en\"",
            &format!("data-languages=\"{tags}\""),
            1,
        )
    });
    &SHELL
}

/// What the page may load and where it may send: its own origin, and nothing else.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
                      img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The page's routes.
pub(super) fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/qr/",
            get(|headers: HeaderMap| async move { file(&headers, &SHELL_FILE) }),
        )
        .route(
            "/qr/style.css",
            get(|headers: HeaderMap| async move { file(&headers, &STYLE_FILE) }),
        )
        .route(
            "/qr/app.js",
            get(|h: HeaderMap| async move { script(&h, 0) }),
        )
        .route(
            "/qr/store.js",
            get(|h: HeaderMap| async move { script(&h, 1) }),
        )
        .route(
            "/qr/ui.js",
            get(|h: HeaderMap| async move { script(&h, 2) }),
        )
        .route(
            "/qr/lang.js",
            get(|h: HeaderMap| async move { script(&h, 3) }),
        )
        .route(
            "/qr/menu.js",
            get(|h: HeaderMap| async move { script(&h, 4) }),
        )
        .route(
            "/qr/cart.js",
            get(|h: HeaderMap| async move { script(&h, 5) }),
        )
        .route(
            "/qr/status.js",
            get(|h: HeaderMap| async move { script(&h, 6) }),
        )
        .route(
            "/qr/money.js",
            get(|h: HeaderMap| async move { script(&h, 7) }),
        )
        .route("/qr/i18n/{file}", get(strings))
}

/// One compiled file: its type, its bytes, and its tag, computed on first use.
struct PageFile {
    content_type: &'static str,
    body: &'static str,
    tag: OnceLock<String>,
}

impl PageFile {
    const fn new(content_type: &'static str, body: &'static str) -> Self {
        Self {
            content_type,
            body,
            tag: OnceLock::new(),
        }
    }

    fn tag(&self) -> &str {
        self.tag.get_or_init(|| entity_tag(self.body.as_bytes()))
    }
}

static SHELL_FILE: LazyLock<PageFile> =
    LazyLock::new(|| PageFile::new("text/html; charset=utf-8", index()));
static STYLE_FILE: PageFile = PageFile::new("text/css; charset=utf-8", STYLE);

/// The scripts, in [`SCRIPTS`]' order.
static SCRIPT_FILES: [PageFile; 8] = {
    const fn js(index: usize) -> PageFile {
        PageFile::new("text/javascript; charset=utf-8", SCRIPTS[index].1)
    }
    [js(0), js(1), js(2), js(3), js(4), js(5), js(6), js(7)]
};

/// The script at `index` in [`SCRIPTS`].
fn script(headers: &HeaderMap, index: usize) -> Response {
    SCRIPT_FILES.get(index).map_or_else(
        || StatusCode::NOT_FOUND.into_response(),
        |page| file(headers, page),
    )
}

/// The shell with no menu drawn in it, as `/qr/` serves it: what a store address answers when the
/// cloud draws no menu, so the page draws its own
/// ([ADR-0330](../../../../docs/adr/0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md)
/// decision 2).
pub(super) fn shell(headers: &HeaderMap) -> Response {
    file(headers, &SHELL_FILE)
}

/// A drawn document, with every header the page's files carry, `public, no-cache` (it carries no
/// credential, so a shared cache may keep it, and must ask again) and `Vary: Accept-Language`
/// (ADR-0330 decision 5).
pub(super) fn drawn(headers: &HeaderMap, built: &super::cache::Built) -> Response {
    let mut response = built.respond(headers, "text/html; charset=utf-8");
    let out = response.headers_mut();
    for (name, value) in page_headers() {
        if name != header::CONTENT_TYPE {
            out.insert(name, value);
        }
    }
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, no-cache"),
    );
    out.append(header::VARY, HeaderValue::from_static("accept-language"));
    response
}

/// The headers every page response carries but its type and its caching.
fn page_headers() -> [(header::HeaderName, HeaderValue); 4] {
    [
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(POLICY),
        ),
        (
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
        (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
    ]
}

/// `GET /qr/i18n/{file}`: `<tag>.json` for a language of [`LANGUAGES`], and nothing else.
async fn strings(headers: HeaderMap, Path(name): Path<String>) -> Response {
    let tag = name.strip_suffix(".json");
    LANGUAGES
        .iter()
        .find(|language| Some(language.tag) == tag)
        .map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |language| file(&headers, &language.file),
        )
}

/// One of the page's files, with the headers every one of them carries: `304` with no body when
/// the browser already holds these bytes.
fn file(request: &HeaderMap, page: &PageFile) -> Response {
    let tag = page.tag();
    let body = if still_fresh(request, tag) {
        None
    } else {
        Some(page.body)
    };
    let status = if body.is_some() {
        StatusCode::OK
    } else {
        StatusCode::NOT_MODIFIED
    };
    let mut response = (status, body.unwrap_or_default()).into_response();
    let out = response.headers_mut();
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(page.content_type),
    );
    for (name, value) in page_headers() {
        out.insert(name, value);
    }
    out.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if let Ok(tag) = HeaderValue::from_str(tag) {
        response.headers_mut().insert(header::ETAG, tag);
    }
    response
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::{LANGUAGES, SCRIPTS, STYLE, index, languages, words};

    /// Every script of the page, one after the other.
    fn script() -> String {
        SCRIPTS
            .iter()
            .map(|(_, body)| *body)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn every_language_has_every_string() {
        let en = words("en");
        assert!(!en.is_empty(), "a string catalogue is a flat JSON object");
        for tag in languages() {
            let other = words(tag);
            assert_eq!(
                en.keys().collect::<Vec<_>>(),
                other.keys().collect::<Vec<_>>(),
                "{tag}"
            );
            assert!(other.values().all(|text| !text.trim().is_empty()), "{tag}");
        }
    }

    /// The page reads its languages from the shell, so it needs no list of its own.
    #[test]
    fn the_shell_names_every_language_the_page_has_words_in() {
        let tags = languages().collect::<Vec<_>>().join(" ");
        assert!(tags.starts_with("en "), "English first: the fallback");
        assert!(index().contains(&format!("data-languages=\"{tags}\"")));
        assert_eq!(words("fr"), words("en"));
    }

    #[test]
    fn every_key_the_page_names_is_in_its_strings() {
        let en = words("en");
        let mut named = 0;
        let script = script();
        for piece in script.split("\"guest.").skip(1) {
            let key = format!(
                "guest.{}",
                piece.split('"').next().expect("a key ends at a quote")
            );
            assert!(en.contains_key(&key), "{key}");
            named += 1;
        }
        assert!(named > 10, "the page names its strings");
        for key in en.keys() {
            assert!(
                script.contains(&format!("\"{key}\"")),
                "{key} is never shown"
            );
        }
    }

    #[test]
    fn the_page_builds_nothing_from_markup() {
        for forbidden in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "eval(",
            "document.write",
        ] {
            assert!(!script().contains(forbidden), "{forbidden}");
        }
    }

    /// ADR-0324 decision 2, with ADR-0332's number: the page's own files (its shell, scripts and
    /// styles) stay within 18 × 1024 + 512 bytes gzip (ADR-0332's one raise, for ADR-0330's
    /// hydration), each file compressed as a browser fetches it. The ceiling only falls: lower it
    /// when the page shrinks, never raise it without a new record.
    #[test]
    fn the_page_stays_within_its_gzip_ceiling() {
        const OWN_FILES_GZIP_MAX: usize = 18 * 1024 + 512;
        let gzip = |body: &str| {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            encoder.write_all(body.as_bytes()).expect("compress");
            encoder.finish().expect("compress").len()
        };
        let total: usize = [index(), STYLE]
            .into_iter()
            .chain(SCRIPTS.iter().map(|(_, body)| *body))
            .map(gzip)
            .sum();
        assert!(
            total <= OWN_FILES_GZIP_MAX,
            "{total} bytes gzip, over {OWN_FILES_GZIP_MAX}"
        );
    }

    /// ADR-0324 decision 2: one language's strings have a budget of their own, apart from the
    /// page's own-files ceiling. A guest fetches one catalogue, so each is held to the ceiling
    /// alone: 1,141 bytes gzip for the largest (`ja.json`) on 2026-12-25, plus 4%, the margin the
    /// till's and the console's entry budgets use (`ui/scripts/bundle-budget.mjs`). Lower it when a catalogue
    /// shrinks; raise it only with the reason here.
    #[test]
    fn each_languages_strings_stay_within_their_budget() {
        const ONE_LANGUAGE_GZIP_MAX: usize = 1_187;
        let gzip = |body: &str| {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            encoder.write_all(body.as_bytes()).expect("compress");
            encoder.finish().expect("compress").len()
        };
        for language in LANGUAGES.iter() {
            let name = language.tag;
            let size = gzip(language.file.body);
            assert!(
                size <= ONE_LANGUAGE_GZIP_MAX,
                "{name} is {size} bytes gzip, over {ONE_LANGUAGE_GZIP_MAX}"
            );
        }
    }

    /// Every script the shell and the modules import is one the page serves.
    #[test]
    fn every_module_imported_is_served() {
        let served: Vec<&str> = SCRIPTS.iter().map(|(name, _)| *name).collect();
        assert!(index().contains("src=\"/qr/app.js\""));
        for (name, body) in SCRIPTS {
            for piece in body.split("from \"./").skip(1) {
                let module = piece.split('"').next().unwrap_or_default();
                assert!(served.contains(&module), "{name} imports {module}");
            }
        }
    }
}
