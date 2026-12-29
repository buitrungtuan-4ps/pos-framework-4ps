// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The neutrality gate: no external vendor's brand name may appear in the production source of
//! `pos-core` or `pos-proto`, and no country's either.
//!
//! This is the automated half of the integration doctrine ([ADR-0083](../../../docs/adr/0083-integration-doctrine.md)).
//! The dependency rule ([ADR-0013](../../../docs/adr/0013-async-strategy.md), enforced by
//! `deps_rule`) already keeps adapter *crates* out of the core's link graph, which is the
//! structural guarantee. But a vendor name can leak into core *logic or data* — an enum
//! variant, a match arm, a string literal compared against — without adding a single
//! dependency edge, and that is exactly the coupling the doctrine forbids: a `pos-core` is a
//! point of sale for anyone, so a Grab, a Shopee, an Ingenico must live in an adapter, an
//! `Open<T>` wire value, or a free-text field — never in a branch here.
//!
//! # Scope, and what is deliberately excluded
//!
//! Only `pos-core` and `pos-proto` are scanned — the layers that must be free even of a
//! vendor *instance*. `pos-ports` legitimately names the *category* it abstracts
//! (`PaymentTerminal`, `DeliveryVendor`) and is governed by the dependency rule and review.
//!
//! Within a scanned file, comments and `#[cfg(test)]` code are excluded, because example
//! data and documentation legitimately name a vendor (a round-trip test authoring a
//! `"GrabFood"` policy, a doc comment describing "a Grab feed"). What remains is production
//! code, and a brand token there is a violation.
//!
//! # Countries
//!
//! What a country does differently is a value its module publishes
//! ([ADR-0005](../../../docs/adr/0005-country-neutral-core.md)), so the core must never ask which
//! country it is in. In the same production code, this refuses a country code as a whole string
//! literal, and a currency code as a literal or a constant such as `CurrencyCode::VND`, but for the
//! line that declares the constant. In `pos-core` and `pos-rules` it also refuses a country's name.
//! `pos-proto` may name one, since its settings' help and its printer languages do.
//!
//! # A tripwire, not a proof
//!
//! The comment stripper does not parse string literals, so a `//` or `/*` inside a string
//! can truncate a line early. That can only *remove* text, so the failure mode is a missed
//! occurrence (a false negative), never a wrongly-broken clean build (a false positive) —
//! the safe direction for a tripwire guarding a currently-clean codebase. The denylist is
//! curated and narrow: unambiguous brand tokens only, never a domain word a vendor also uses
//! (`pax` is covers, `upi` is a payment rail). Extending it is a one-line change.

use std::collections::BTreeSet;
use std::path::Path;

use super::{Error, repo_root};
use crate::Finding;

/// The crates whose production source must not name a vendor.
const SCANNED: [&str; 2] = ["pos-core", "pos-proto"];

/// Brand tokens that may not appear in scanned production code. Lowercase; matched against
/// lowercased identifier words (so `Grab`, `GRAB`, `grab_food`'s `grab` all hit, and
/// `grabbed` — a different word — does not). Compound brands are listed in both their split
/// and joined forms because tokenisation splits on non-alphanumerics but not on case.
const DENYLIST: &[&str] = &[
    // Delivery / food marketplaces.
    "grab",
    "grabfood",
    "grabexpress",
    "grabkitchen",
    "shopee",
    "shopeefood",
    "ahamove",
    "capichi",
    "foodpanda",
    "gojek",
    "gofood",
    "baemin",
    "doordash",
    "ubereats",
    "deliveroo",
    "lalamove",
    // Payment acquirers / wallets (unambiguous brands only).
    "grabpay",
    "momo",
    "zalopay",
    "vnpay",
    "shopeepay",
    "paytm",
    "phonepe",
    "razorpay",
    "ingenico",
    "verifone",
    "adyen",
    "sumup",
    "alipay",
    // Fiscal / e-invoice / ERP vendors.
    "viettel",
    "vnpt",
    "misa",
    "easyinvoice",
];

/// The crates whose production source must not carry a country or currency code.
const COUNTRY_SCANNED: [&str; 3] = ["pos-core", "pos-rules", "pos-proto"];

/// The crates that may not name a country either.
const NAMELESS: [&str; 2] = ["crates/pos-core/", "crates/pos-rules/"];

/// Country codes a store may be in, matched as a whole string literal. `ID` is left out: here it is
/// the word.
const COUNTRY_CODES: [&str; 14] = [
    "VN", "JP", "IN", "TH", "KR", "SG", "MY", "PH", "KH", "CN", "US", "GB", "FR", "DE",
];

/// Currencies a store may trade in, matched in capitals as whole words.
const CURRENCIES: [&str; 14] = [
    "VND", "JPY", "INR", "USD", "THB", "KRW", "SGD", "EUR", "GBP", "IDR", "MYR", "PHP", "KHR",
    "CNY",
];

/// Countries by name, and their adjectives, lowercase.
const COUNTRIES: [&str; 18] = [
    "vietnam",
    "vietnamese",
    "japan",
    "japanese",
    "india",
    "indian",
    "thailand",
    "thai",
    "korea",
    "korean",
    "singapore",
    "indonesia",
    "malaysia",
    "philippines",
    "cambodia",
    "cambodian",
    "china",
    "chinese",
];

/// One offending occurrence.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    /// One-based line the token was found on.
    pub line: u32,
    /// The brand, country or currency, as listed.
    pub token: String,
}

/// Every denylisted brand in one file's production code.
#[must_use]
pub fn scan(contents: &str) -> Vec<Hit> {
    let denylist: BTreeSet<&str> = DENYLIST.iter().copied().collect();
    hits(contents, |code| {
        words(code)
            .map(str::to_ascii_lowercase)
            .filter(|word| denylist.contains(word.as_str()))
            .collect()
    })
}

/// Every country or currency in one file's production code; a country's name only where `names`.
#[must_use]
pub fn scan_countries(contents: &str, names: bool) -> Vec<Hit> {
    hits(contents, |code| {
        let mut found = Vec::new();
        // The odd pieces between quotes are the string literals.
        for literal in code.split('"').skip(1).step_by(2) {
            if COUNTRY_CODES.contains(&literal) {
                found.push(literal.to_owned());
            }
        }
        let declares = |word: &str| {
            code.trim_start()
                .starts_with(&format!("pub const {word}: Self"))
        };
        let mut currencies: Vec<&str> = words(code)
            .filter(|word| CURRENCIES.contains(word) && !declares(word))
            .collect();
        currencies.dedup();
        found.extend(currencies.into_iter().map(str::to_owned));
        if names {
            found.extend(
                words(code)
                    .map(str::to_ascii_lowercase)
                    .filter(|word| COUNTRIES.contains(&word.as_str())),
            );
        }
        found
    })
}

/// The words of a line of code.
fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// What `find` finds on each line of production code.
///
/// Pure: no filesystem, no clock. Comments and `#[cfg(test)]` blocks are removed first.
fn hits(contents: &str, find: impl Fn(&str) -> Vec<String>) -> Vec<Hit> {
    let mut hits = Vec::new();

    let mut in_block_comment = false;
    // Skipping the body of a `#[cfg(test)]` item by brace depth. `pending` means the
    // attribute has been seen and we are waiting for the opening brace of its item.
    let mut pending_test = false;
    let mut skipping = false;
    let mut depth: i32 = 0;

    for (index, raw) in contents.lines().enumerate() {
        let line = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let code = strip_comments(raw, &mut in_block_comment);

        if skipping {
            depth += brace_delta(&code);
            if depth <= 0 {
                skipping = false;
            }
            continue;
        }

        if !pending_test && code.contains("#[cfg(test)]") {
            pending_test = true;
        }
        if pending_test {
            if let Some(open) = code.find('{') {
                depth = brace_delta(&code[open..]);
                pending_test = false;
                skipping = depth > 0;
            } else if code.trim_end().ends_with(';') {
                // `mod tests;`: the tests are a file of their own.
                pending_test = false;
            }
            // Never scan an attribute or item-declaration line of a test block.
            continue;
        }

        hits.extend(find(&code).into_iter().map(|token| Hit { line, token }));
    }

    hits
}

/// The net change in brace depth on a line: `{` is `+1`, `}` is `-1`.
fn brace_delta(code: &str) -> i32 {
    code.chars().fold(0, |acc, c| match c {
        '{' => acc + 1,
        '}' => acc - 1,
        _ => acc,
    })
}

/// Removes block (`/* */`) and line (`//`) comments from one line, carrying the block-comment
/// state across lines. Does not understand string literals — see the module note on why the
/// resulting bias toward false negatives is the safe one.
fn strip_comments(line: &str, in_block: &mut bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if *in_block {
            if c == '*' && next == Some('/') {
                *in_block = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            *in_block = true;
            i += 2;
            continue;
        }
        if c == '/' && next == Some('/') {
            break;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Evaluates the gate against already-read files: `(repository-relative path, contents)`.
///
/// Pure, so it can be tested against literal fixtures.
#[must_use]
pub fn check(files: &[(String, String)]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (path, contents) in files {
        for hit in scan(contents) {
            findings.push(
                Finding::new(
                    path,
                    "vendor-neutral-core",
                    format!(
                        "names the vendor `{}` in production code — the core is vendor-neutral",
                        hit.token
                    ),
                )
                .at_line(hit.line)
                .with_hint(
                    "move the vendor behind a port/adapter, an `Open<T>` wire value, or a \
                     free-text field (ADR-0083); if this is example data or documentation, it \
                     belongs in a `#[cfg(test)]` block or a comment",
                ),
            );
        }
    }
    findings.sort_by(|a, b| (&a.file, &a.line, &a.message).cmp(&(&b.file, &b.line, &b.message)));
    findings
}

/// Evaluates the country half against already-read files, as [`check`] does the vendor half.
#[must_use]
pub fn check_countries(files: &[(String, String)]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (path, contents) in files {
        let names = NAMELESS.iter().any(|dir| path.starts_with(dir));
        for hit in scan_countries(contents, names) {
            findings.push(
                Finding::new(
                    path,
                    "vendor-neutral-core",
                    format!(
                        "names `{}` in production code — the core is country-neutral",
                        hit.token
                    ),
                )
                .at_line(hit.line)
                .with_hint(
                    "publish what differs as a value of the country module and read the value \
                     (ADR-0005); an example belongs in a `#[cfg(test)]` block or a comment",
                ),
            );
        }
    }
    findings
}

/// Reads the scanned crates' source and evaluates the gate.
pub fn run(_args: &[String]) -> Result<Vec<Finding>, Error> {
    let root = repo_root();
    let read = |crates: &[&str]| -> Result<Vec<(String, String)>, Error> {
        let mut files = Vec::new();
        for crate_name in crates {
            let src = root.join("crates").join(crate_name).join("src");
            if src.is_dir() {
                collect_rs(&src, &root, &mut files)?;
            }
        }
        files.sort();
        Ok(files)
    };
    let mut findings = check(&read(&SCANNED)?);
    findings.extend(check_countries(&read(&COUNTRY_SCANNED)?));
    Ok(findings)
}

/// Recursively collects `.rs` files under `dir` but its test files, keyed by their path relative to `root`.
fn collect_rs(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) -> Result<(), Error> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        // `tests.rs` or `tests/`, declared by a `#[cfg(test)] mod tests;`.
        if path.file_stem().is_some_and(|stem| stem == "tests") {
            continue;
        }
        if path.is_dir() {
            collect_rs(&path, root, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            out.push((rel, std::fs::read_to_string(&path)?));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests. A check nobody has watched fail is not a check.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::{check, check_countries, scan, scan_countries};

    #[test]
    fn clean_production_code_passes() {
        let code = "pub struct Order { channel: Open<SalesChannel> }\nfn total() -> Money { Money::ZERO }\n";
        assert!(
            scan(code).is_empty(),
            "clean code was flagged: {:?}",
            scan(code)
        );
    }

    #[test]
    fn a_vendor_in_a_line_comment_is_ignored() {
        let code = "let x = 1; // a Grab feed and a Shopee feed each get a plan\n";
        assert!(
            scan(code).is_empty(),
            "a comment was scanned: {:?}",
            scan(code)
        );
    }

    #[test]
    fn a_vendor_in_a_doc_comment_is_ignored() {
        let code =
            "/// The same menu is shown to a Grab feed and a POS terminal alike.\npub fn f() {}\n";
        assert!(scan(code).is_empty());
    }

    #[test]
    fn a_vendor_in_a_block_comment_is_ignored() {
        let code = "/* authored as\n   a Grab policy */\npub fn f() {}\n";
        assert!(scan(code).is_empty());
    }

    #[test]
    fn a_vendor_in_a_cfg_test_module_is_ignored() {
        let code = "\
pub fn f() {}
#[cfg(test)]
mod tests {
    fn a() {
        let node = policy(DisplayName::new(\"GrabFood\"));
    }
}
";
        assert!(
            scan(code).is_empty(),
            "test code was scanned: {:?}",
            scan(code)
        );
    }

    #[test]
    fn a_vendor_in_a_cfg_test_module_on_one_line_is_ignored() {
        let code = "pub fn f() {}\n#[cfg(test)] mod tests { fn a() { let _ = \"grab\"; } }\npub fn g() {}\n";
        assert!(
            scan(code).is_empty(),
            "inline test module was scanned: {:?}",
            scan(code)
        );
    }

    #[test]
    fn a_vendor_in_a_match_arm_is_caught() {
        let code = "match channel {\n    \"Grab\" => dispatch(),\n    _ => {}\n}\n";
        let hits = scan(code);
        assert_eq!(hits.len(), 1, "expected one hit: {hits:?}");
        assert_eq!(hits[0].token, "grab");
        assert_eq!(hits[0].line, 2);
    }

    #[test]
    fn a_vendor_in_an_identifier_is_caught() {
        let code = "fn grab_fee() -> Money { Money::ZERO }\n";
        let hits = scan(code);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].token, "grab");
    }

    #[test]
    fn a_camel_case_compound_brand_is_caught() {
        let code = "let v = GrabExpress::new();\n";
        let hits = scan(code);
        assert_eq!(hits.len(), 1, "compound brand missed: {hits:?}");
        assert_eq!(hits[0].token, "grabexpress");
    }

    #[test]
    fn resuming_after_a_test_module_scans_again() {
        let code = "\
#[cfg(test)]
mod tests {
    fn a() { let _ = \"grab\"; }
}
fn prod() { let _ = misa(); }
";
        let hits = scan(code);
        assert_eq!(
            hits.len(),
            1,
            "did not resume scanning after the test module: {hits:?}"
        );
        assert_eq!(hits[0].token, "misa");
    }

    #[test]
    fn a_domain_word_that_is_not_a_brand_passes() {
        // `pax` (covers) and `upi` (a payment rail) are deliberately not on the denylist.
        let code = "struct Seat { pax: u16 }\nfn upi_qr() {}\n";
        assert!(
            scan(code).is_empty(),
            "a domain word was flagged: {:?}",
            scan(code)
        );
    }

    #[test]
    fn a_test_module_in_its_own_file_hides_nothing_after_it() {
        let code = "#[cfg(test)]\nmod tests;\nfn prod() { let _ = misa(); }\n";
        assert_eq!(scan(code).len(), 1);
    }

    #[test]
    fn a_branch_on_a_country_or_a_currency_is_caught() {
        let tokens = |code: &str, names| -> Vec<String> {
            scan_countries(code, names)
                .into_iter()
                .map(|hit| hit.token)
                .collect()
        };
        assert_eq!(tokens("if country == \"VN\" { a() }\n", false), ["VN"]);
        assert_eq!(
            tokens("let whole = currency == CurrencyCode::JPY;\n", false),
            ["JPY"]
        );
        assert_eq!(tokens("fn vietnam_rate() {}\n", true), ["vietnam"]);
        assert!(tokens("fn vietnam_rate() {}\n", false).is_empty());
        // What is not a country: a currency's own constant, a paper language, words in capitals.
        for clean in [
            "    pub const VND: Self = Self(*b\"VND\");\n",
            "    Vietnamese = \"VI\",\n",
            "const CLOCK_IN: &str = \"SUM\"; // a store in \"VN\"\n",
        ] {
            assert!(tokens(clean, false).is_empty(), "{clean}");
        }
    }

    #[test]
    fn only_the_core_may_not_name_a_country() {
        let code = || "fn f() { say(\"a store in Japan\") }\n".to_owned();
        let files = vec![
            ("crates/pos-core/src/x.rs".to_owned(), code()),
            ("crates/pos-proto/src/x.rs".to_owned(), code()),
        ];
        let findings = check_countries(&files);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].file, "crates/pos-core/src/x.rs");
    }

    #[test]
    fn check_reports_the_file_and_line() {
        let files = vec![(
            "crates/pos-core/src/x.rs".to_owned(),
            "fn f() { let _ = shopee(); }\n".to_owned(),
        )];
        let findings = check(&files);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].file, "crates/pos-core/src/x.rs");
        assert_eq!(findings[0].line, Some(1));
    }
}
