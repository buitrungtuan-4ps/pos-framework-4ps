//! The till's and the console's words use the product names and carry no brand
//! ([ADR-0274](../../../docs/adr/0274-pos-is-a-community-framework-product-names-and-no-brand.md)
//! decision 7, run by `cargo xtask i18n`).
//!
//! A catalogue text fails when, outside code, it holds:
//!
//! - a company brand, in any language;
//! - a retired name for a product: box, back office, dashboard, store PC, POS Station, a bare
//!   "cloud" or "print agent" (not after "POS "), and in Vietnamese hộp, đám mây, bảng điều khiển,
//!   máy POS, máy bán hàng, tác nhân in, Máy in đại diện; in Japanese ボックス, バックオフィス,
//!   ダッシュボード, クラウド, 店舗PC, プリントエージェント;
//! - "terminal" for anything but a card terminal: in English after "card " or "payment " only, in
//!   Japanese 端末 only in 決済端末 or セルフオーダー端末.
//!
//! Code is not text: a simple placeholder (`{name}`), a backtick span and a token naming a file,
//! a path or `pos-edge` keep their spelling. The glossary (`docs/glossary.md`) lists the names.

use crate::Finding;

const RULE: &str = "i18n";

/// A word a catalogue may not use, and the text right before it that makes it allowed.
struct Retired {
    word: &'static str,
    allowed_after: &'static [&'static str],
    whole_word: bool,
}

const fn word(word: &'static str, allowed_after: &'static [&'static str]) -> Retired {
    Retired {
        word,
        allowed_after,
        whole_word: true,
    }
}

const fn part(word: &'static str, allowed_after: &'static [&'static str]) -> Retired {
    Retired {
        word,
        allowed_after,
        whole_word: false,
    }
}

/// A brand, in every language.
const BRANDS: [Retired; 4] = [
    part("pizza 4p", &[]),
    part("4p's", &[]),
    part("4p\u{2019}s", &[]),
    part("pizza4ps", &[]),
];

const ENGLISH: [Retired; 14] = [
    word("box", &[]),
    word("boxes", &[]),
    word("back office", &[]),
    word("back-office", &[]),
    word("dashboard", &[]),
    word("store pc", &[]),
    word("pos station", &[]),
    word("pos terminal", &[]),
    word("cloud", &["pos "]),
    word("terminal", &["card ", "payment "]),
    word("terminals", &["card ", "payment "]),
    word("print agent", &["pos "]),
    word("print agents", &["pos "]),
    word("edge", &[]),
];

const VIETNAMESE: [Retired; 10] = [
    word("hộp", &[]),
    word("đám mây", &[]),
    word("bảng điều khiển", &[]),
    word("máy in đại diện", &[]),
    word("tác nhân in", &[]),
    word("máy pos", &[]),
    word("máy bán hàng", &[]),
    word("pos station", &[]),
    word("back office", &[]),
    word("cloud", &["pos "]),
];

const JAPANESE: [Retired; 8] = [
    part("ボックス", &["サンド"]),
    part("バックオフィス", &[]),
    part("ダッシュボード", &[]),
    part("クラウド", &[]),
    part("店舗pc", &[]),
    part("プリントエージェント", &[]),
    part("pos station", &[]),
    part("端末", &["決済", "セルフオーダー"]),
];

/// The words a language's catalogue may not use, brands included.
fn retired(language: &str) -> Vec<&'static Retired> {
    let own: &[Retired] = match language {
        "en" => &ENGLISH,
        "vi" => &VIETNAMESE,
        "ja" => &JAPANESE,
        _ => &[],
    };
    BRANDS.iter().chain(own).collect()
}

/// The text a person reads: lower case, with code taken out.
pub(super) fn readable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    let mut placeholder = String::new();
    let mut in_placeholder = false;
    for c in text.chars() {
        if in_code {
            in_code = c != '`';
            continue;
        }
        if in_placeholder {
            if c == '}' {
                in_placeholder = false;
                placeholder.clear();
                continue;
            }
            if c.is_alphanumeric() || c == '_' {
                placeholder.push(c);
                continue;
            }
            // Not a simple placeholder (an ICU plural or select): its words are read.
            in_placeholder = false;
            out.push('{');
            out.push_str(&placeholder);
            placeholder.clear();
        }
        match c {
            '`' => in_code = true,
            '{' => in_placeholder = true,
            _ => out.push(c),
        }
    }
    out.split_whitespace()
        .filter(|token| !is_code_token(token))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A token naming a file, a path or the store server's binary.
fn is_code_token(token: &str) -> bool {
    token.contains('/')
        || token.contains(".toml")
        || token.contains("pos-edge")
        || token.contains("pos_edge")
}

/// A character that continues a word, so a phrase next to it is not a whole word.
pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == '.'
}

/// Whether `text` uses `rule`'s word where it is not allowed.
fn uses(text: &str, rule: &Retired) -> bool {
    text.match_indices(rule.word).any(|(at, found)| {
        let before = &text[..at];
        let after = &text[at + found.len()..];
        let bounded = !rule.whole_word
            || (!before.chars().next_back().is_some_and(is_word_char)
                && !after.chars().next().is_some_and(is_word_char));
        bounded
            && !rule
                .allowed_after
                .iter()
                .any(|allowed| before.ends_with(allowed))
    })
}

/// The findings for one catalogue: `entries` are its keys and texts.
#[must_use]
pub fn findings(file: &str, language: &str, entries: &[(String, String)]) -> Vec<Finding> {
    let rules = retired(language);
    let mut findings = Vec::new();
    for (key, text) in entries {
        let read = readable(text);
        for rule in rules.iter().filter(|rule| uses(&read, rule)) {
            findings.push(
                Finding::new(file, RULE, format!("`{key}` says \u{201c}{}\u{201d}", rule.word))
                    .with_hint("use the product names and the device roles in docs/glossary.md (ADR-0274): POS Cloud, POS Console, POS Store Server, POS Print Agent, a till; no brand"),
            );
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::findings;

    fn check(language: &str, text: &str) -> usize {
        findings("x.json", language, &[("k".to_owned(), text.to_owned())]).len()
    }

    #[test]
    fn the_product_names_pass() {
        assert_eq!(check("en", "POS Cloud did not accept that code."), 0);
        assert_eq!(check("en", "Ask the card terminal again"), 0);
        assert_eq!(check("en", "Choose a POS Print Agent"), 0);
        assert_eq!(check("vi", "Không kết nối được POS Cloud"), 0);
        assert_eq!(check("ja", "決済端末で取消してください"), 0);
        assert_eq!(check("ja", "デモ用デリバリー（サンドボックス）"), 0);
    }

    #[test]
    fn a_retired_name_fails() {
        assert_eq!(check("en", "Claim a box"), 1);
        assert_eq!(check("en", "The cloud refuses it"), 1);
        assert_eq!(check("en", "Devices → Terminals"), 1);
        assert_eq!(check("vi", "Máy in đại diện"), 1);
        assert_eq!(check("vi", "Két của mọi máy POS"), 1);
        assert_eq!(check("ja", "この端末を登録"), 1);
    }

    #[test]
    fn a_brand_fails_in_every_language() {
        assert_eq!(check("en", "Pizza 4P's — Back office"), 3);
        assert_eq!(check("vi", "ví dụ: jordan@pizza4ps.example"), 1);
        assert_eq!(check("ja", "例: Pizza 4P's"), 2);
    }

    #[test]
    fn code_keeps_its_spelling() {
        assert_eq!(check("en", "Connecting to {cloud}…"), 0);
        assert_eq!(
            check("en", "Install it at /etc/pos-edge/env, beside cloud.toml"),
            0
        );
        assert_eq!(check("en", "Run `box` here"), 0);
    }

    #[test]
    fn a_plural_is_read() {
        assert_eq!(
            check(
                "en",
                "{count, plural, one {The cloud refuses it} other {#}}"
            ),
            1
        );
    }
}
