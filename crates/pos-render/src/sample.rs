// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A few characters of each script this framework can name, which only a font for it can draw.

/// One representative sample per script, chosen so that a face claiming the script but missing its
/// distinctive characters fails the probe. The Vietnamese sample is deliberately not plain Latin:
/// a font can cover ASCII and still lack `ệ`, which is exactly the failure that made a Vietnamese
/// ticket unprintable.
pub(crate) const PROBES: [(&str, &str); 8] = [
    ("Latin", "Aa1"),
    ("Vietnamese", "ệỗưừẩ"),
    ("Japanese", "寿司かなカナ"),
    ("Chinese", "菜单"),
    ("Korean", "한식"),
    ("Devanagari", "नमस्ते"),
    ("Thai", "อาหาร"),
    ("Arabic", "طعام"),
];

/// Text only a font for `language` (a BCP 47 tag) can draw, from [`PROBES`]: what a printer's test
/// page prints to show that the store's script comes out. `None` for a language whose script every
/// font has, or one without a probe here.
#[must_use]
pub fn sample_for(language: &str) -> Option<&'static str> {
    let primary = language
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let script = match primary.as_str() {
        "vi" => "Vietnamese",
        "ja" => "Japanese",
        "zh" => "Chinese",
        "ko" => "Korean",
        "hi" | "mr" | "ne" => "Devanagari",
        "th" => "Thai",
        "ar" | "fa" | "ur" => "Arabic",
        _ => return None,
    };
    PROBES
        .iter()
        .find(|(name, _)| *name == script)
        .map(|(_, sample)| *sample)
}

#[cfg(test)]
mod tests {
    use super::sample_for;

    #[test]
    fn a_language_is_sampled_in_its_own_script() {
        assert_eq!(sample_for("vi-VN"), Some("ệỗưừẩ"));
        assert_eq!(sample_for("hi"), Some("नमस्ते"));
        assert_eq!(sample_for("en"), None);
    }
}
