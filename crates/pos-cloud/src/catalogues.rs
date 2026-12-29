// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The interface languages, and each front end's words in them, compiled in.
//!
//! The one list the cloud keeps: the guest page it serves, the till's messages it shows HQ, and the
//! console's names for a new tenant's roles all come from here. It is the register,
//! `packages/shared/i18n/languages.json`, in its order; `cargo xtask i18n` fails when it is not
//! (`docs/languages.md`).

/// Each language's tag with its catalogue in one front end's directory.
macro_rules! languages {
    ($directory:literal) => {
        languages![$directory; "en", "vi", "ja"]
    };
    ($directory:literal; $($tag:literal),+) => {
        &[$(($tag, include_str!(concat!("../../../", $directory, "/", $tag, ".json")))),+]
    };
}

/// A language's tag and its catalogue, a flat JSON object of texts by key.
type Catalogue = (&'static str, &'static str);

/// The guest page's.
pub(crate) const GUEST: &[Catalogue] = languages!["guest/i18n"];

/// The till's.
pub(crate) const TILL: &[Catalogue] = languages!["ui/src/i18n"];

/// The console's.
pub(crate) const CONSOLE: &[Catalogue] = languages!["dashboard/src/i18n"];

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{CONSOLE, GUEST, TILL};

    #[test]
    fn every_catalogue_parses_and_english_comes_first() {
        for catalogues in [GUEST, TILL, CONSOLE] {
            assert_eq!(
                catalogues.first().map(|(tag, _)| *tag),
                Some("en"),
                "the fallback"
            );
            for (tag, text) in catalogues {
                let words: BTreeMap<String, String> =
                    serde_json::from_str(text).expect("a flat object of texts");
                assert!(!words.is_empty(), "{tag}");
            }
        }
    }
}
