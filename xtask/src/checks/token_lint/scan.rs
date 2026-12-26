// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Finding the values a front end writes instead of naming a token.
//!
//! Two readers, one per kind of file. A script (`.ts`, `.tsx`) is lexed far enough to tell its
//! string and template text from its code and comments: a class list is text, and `items[0]` or a
//! computed key `[key]:` is code. A stylesheet is read declaration by declaration, so a value is
//! checked and a selector or an `@media` prelude is not. Neither is a full parser, and neither
//! needs to be: what is counted is text a reviewer can find on the line the finding names.

/// What kind of untokenised value a hit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A Tailwind arbitrary value, variant or property: `min-h-[56px]`, `[&_button]:`, `data-[over]:`.
    Arbitrary,
    /// A numeric stacking utility (`z-10`) or a numeric `z-index` declaration.
    ZIndex,
    /// A colour written as a value (`#fff`, `rgb(…)`, `oklch(…)`) or a stock palette utility
    /// (`bg-black`, `text-red-500`) rather than a palette token.
    Colour,
    /// A length written as a number and a unit (`56px`, `20rem`, `85dvh`).
    Size,
    /// An inline `style=` attribute on a JSX element.
    InlineStyle,
}

impl Kind {
    /// Every kind, in the order the baseline writes them.
    pub const ALL: [Kind; 5] = [
        Kind::Arbitrary,
        Kind::ZIndex,
        Kind::Colour,
        Kind::Size,
        Kind::InlineStyle,
    ];

    /// The key the baseline uses.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Kind::Arbitrary => "arbitrary",
            Kind::ZIndex => "z_index",
            Kind::Colour => "colour",
            Kind::Size => "size",
            Kind::InlineStyle => "inline_style",
        }
    }

    /// The kind a baseline key names.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// What to use instead, for a finding's hint.
    #[must_use]
    pub fn remedy(self) -> &'static str {
        match self {
            Kind::Arbitrary => {
                "name a token from packages/shared/styles (a utility, or `prop-(--token)`)"
            }
            Kind::ZIndex => {
                "use one of the four layers in scale.css (`z-(--z-bar)`), or the top layer"
            }
            Kind::Colour => "use a palette token (`bg-surface`, `text-danger`, `var(--color-…)`)",
            Kind::Size => "use a spacing, target or layout size token",
            Kind::InlineStyle => "put the value in a token and the styling in a class",
        }
    }
}

/// One untokenised value: its kind, the one-based line it is on, and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// What it is.
    pub kind: Kind,
    /// The one-based line it starts on.
    pub line: u32,
    /// The text that was counted.
    pub text: String,
}

/// The size units a length literal may carry.
const UNITS: &[&str] = &[
    "px", "rem", "em", "vh", "vw", "dvh", "dvw", "svh", "svw", "lvh", "lvw", "vmin", "vmax", "ch",
];

/// The functions that write a colour by value.
const COLOUR_FUNCTIONS: &[&str] = &[
    "rgb(", "rgba(", "hsl(", "hsla(", "hwb(", "lab(", "lch(", "oklab(", "oklch(", "color(",
];

/// Tailwind's stock palette, which the token files do not use: a utility naming one is a colour
/// chosen at the element rather than in the palette.
const STOCK_COLOURS: &[&str] = &[
    "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue",
    "indigo", "violet", "purple", "fuchsia", "pink", "rose", "slate", "gray", "zinc", "neutral",
    "stone", "black", "white",
];

/// The utilities that take a colour.
const COLOUR_UTILITIES: &[&str] = &[
    "bg",
    "text",
    "border",
    "ring",
    "fill",
    "stroke",
    "outline",
    "divide",
    "from",
    "via",
    "to",
    "shadow",
    "decoration",
    "caret",
    "accent",
    "placeholder",
];

/// The line `offset` is on, given the line `start` began on.
fn line_at(text: &str, offset: usize, start: u32) -> u32 {
    let newlines = text[..offset].bytes().filter(|byte| *byte == b'\n').count();
    start.saturating_add(u32::try_from(newlines).unwrap_or(u32::MAX))
}

/// Whether `token`, one word of a class list, is a Tailwind arbitrary value, variant or property.
///
/// A non-empty `[…]` counts when it closes the token, or is followed by `:` (a variant) or `/` (an
/// opacity), and either follows a `-` (`min-h-[56px]`, `data-[over]:`), or opens the token or a
/// variant and is a variant itself (`[&_button]:`) or a `property:value` (`[grid-row:2]`). So a
/// pattern in a string (`[a-z]+`), an address (`[::1]`) or `[]` is not one.
fn is_arbitrary(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.iter().enumerate().any(|(index, byte)| {
        if *byte != b'[' {
            return false;
        }
        let Some(length) = token[index..].find(']') else {
            return false;
        };
        let inside = &token[index + 1..index + length];
        let next = bytes.get(index + length + 1).copied();
        let closes = matches!(next, None | Some(b':' | b'/'));
        if inside.is_empty() || !closes {
            return false;
        }
        let before = index.checked_sub(1).map(|at| bytes[at]);
        match before {
            Some(b'-') => true,
            None | Some(b':' | b'!') => {
                let property = inside.split_once(':').is_some_and(|(name, value)| {
                    !name.is_empty()
                        && !value.is_empty()
                        && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
                });
                next == Some(b':') || property
            }
            _ => false,
        }
    })
}

/// `token` with every `[…]` removed, so what is inside an arbitrary value is not counted twice.
fn outside_brackets(token: &str) -> String {
    let mut depth = 0_usize;
    token
        .chars()
        .filter(|character| match character {
            '[' => {
                depth += 1;
                false
            }
            ']' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

/// The utility a class token applies once its variants (`hover:`, `terminal:`) and its `!` and
/// `-` prefixes are taken off.
fn utility(token: &str) -> &str {
    let last = token.rsplit(':').next().unwrap_or(token);
    last.trim_start_matches(['!', '-'])
}

/// Whether `utility` is a numeric stacking utility, `z-10`.
fn is_numeric_z(utility: &str) -> bool {
    utility
        .strip_prefix("z-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Whether `utility` paints with Tailwind's stock palette: `bg-black`, `text-red-500/50`.
fn is_stock_colour(utility: &str) -> bool {
    let utility = utility.split('/').next().unwrap_or(utility);
    COLOUR_UTILITIES.iter().any(|prefix| {
        utility
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|rest| {
                let (name, shade) = rest.split_once('-').unwrap_or((rest, ""));
                STOCK_COLOURS.contains(&name)
                    && (shade.is_empty() || shade.bytes().all(|byte| byte.is_ascii_digit()))
            })
    })
}

/// The colours written by value in `text`: hex colours and colour functions.
fn colour_literals(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'#' {
            let digits = bytes[index + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                .count();
            let hex = &text[index + 1..index + 1 + digits];
            if matches!(digits, 3 | 4 | 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                found.push((index, format!("#{hex}")));
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    for function in COLOUR_FUNCTIONS {
        let mut from = 0;
        while let Some(at) = lower[from..].find(function) {
            let index = from + at;
            let starts_word = index == 0 || !lower.as_bytes()[index - 1].is_ascii_alphanumeric();
            if starts_word {
                found.push((index, (*function).to_owned()));
            }
            from = index + function.len();
        }
    }
    found
}

/// The lengths written as a number and a unit in `text`.
fn size_literals(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let starts = (bytes[index].is_ascii_digit() || bytes[index] == b'.')
            && (index == 0
                || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'.'));
        if !starts {
            index += 1;
            continue;
        }
        let number = bytes[index..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
            .count();
        let after = index + number;
        let letters = bytes[after..]
            .iter()
            .take_while(|byte| byte.is_ascii_alphabetic())
            .count();
        let unit = &text[after..after + letters];
        let numeric = text[index..after].bytes().any(|byte| byte.is_ascii_digit());
        if numeric && UNITS.contains(&unit) {
            found.push((index, text[index..after + letters].to_owned()));
        }
        index = after + letters.max(1);
    }
    found
}

/// The hits in one piece of string or template text that starts on line `start`.
fn scan_text(text: &str, start: u32, hits: &mut Vec<Hit>) {
    let mut offset = 0;
    for token in text.split_inclusive(char::is_whitespace) {
        let at = offset;
        offset += token.len();
        let token = token.trim_end();
        if token.is_empty() {
            continue;
        }
        let line = line_at(text, at, start);
        let mut push = |kind, text: &str| {
            hits.push(Hit {
                kind,
                line,
                text: text.to_owned(),
            });
        };
        if is_arbitrary(token) {
            push(Kind::Arbitrary, token);
        }
        let outside = outside_brackets(token);
        let utility = utility(&outside);
        if is_numeric_z(utility) {
            push(Kind::ZIndex, token);
        }
        if is_stock_colour(utility) {
            push(Kind::Colour, token);
        }
        for (_, literal) in colour_literals(&outside) {
            push(Kind::Colour, &literal);
        }
        for (_, literal) in size_literals(&outside) {
            push(Kind::Size, &literal);
        }
    }
}

/// A script lexed far enough to tell text from code.
struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    position: usize,
    line: u32,
    /// The last byte of code that was not white space, to tell a regular expression from a division
    /// (and from the `/` of a JSX closing tag, which follows `<`, or of `/>`, which follows `}`).
    previous: u8,
    hits: Vec<Hit>,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            position: 0,
            line: 1,
            previous: b'{',
            hits: Vec::new(),
        }
    }

    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.position + ahead).copied().unwrap_or(0)
    }

    /// Moves one byte on, counting lines.
    fn bump(&mut self) {
        if self.peek(0) == b'\n' {
            self.line += 1;
        }
        self.position += 1;
    }

    /// Lexes code until the end, or, inside a template's `${…}`, until its closing brace.
    fn code(&mut self, in_substitution: bool) {
        let mut depth = 0_usize;
        while self.position < self.bytes.len() {
            let byte = self.peek(0);
            match byte {
                b'/' if self.peek(1) == b'/' => self.skip_until(b"\n"),
                b'/' if self.peek(1) == b'*' => self.skip_until(b"*/"),
                b'/' if b"(,=:[!&|?{;+-*%~^".contains(&self.previous) => self.regex(),
                b'"' | b'\'' => self.string(byte),
                b'`' => self.template(),
                b'{' => {
                    depth += 1;
                    self.bump();
                }
                b'}' if in_substitution && depth == 0 => {
                    self.bump();
                    return;
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    self.bump();
                }
                _ => {
                    self.inline_style();
                    self.bump();
                }
            }
            if !byte.is_ascii_whitespace() {
                self.previous = byte;
            }
        }
    }

    /// Counts a JSX `style=` attribute starting here: `style` after white space, then `={` or `="`.
    fn inline_style(&mut self) {
        let rest = &self.bytes[self.position..];
        let after_space = self.position > 0 && self.bytes[self.position - 1].is_ascii_whitespace();
        if after_space && (rest.starts_with(b"style={") || rest.starts_with(b"style=\"")) {
            self.hits.push(Hit {
                kind: Kind::InlineStyle,
                line: self.line,
                text: "style=".to_owned(),
            });
        }
    }

    fn skip_until(&mut self, end: &[u8]) {
        while self.position < self.bytes.len() && !self.bytes[self.position..].starts_with(end) {
            self.bump();
        }
        for _ in 0..end.len() {
            if self.position < self.bytes.len() {
                self.bump();
            }
        }
    }

    /// A regular expression literal, skipped: its text is a pattern, not a class list.
    fn regex(&mut self) {
        self.bump();
        let mut in_class = false;
        while self.position < self.bytes.len() {
            match self.peek(0) {
                b'\\' => self.bump(),
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => break,
                b'\n' => return,
                _ => {}
            }
            self.bump();
        }
        self.bump();
    }

    /// A quoted string, whose text is scanned.
    fn string(&mut self, quote: u8) {
        self.bump();
        let start = self.position;
        let line = self.line;
        while self.position < self.bytes.len() && self.peek(0) != quote && self.peek(0) != b'\n' {
            if self.peek(0) == b'\\' {
                self.bump();
            }
            self.bump();
        }
        scan_text(&self.source[start..self.position], line, &mut self.hits);
        self.bump();
    }

    /// A template literal: its text pieces are scanned, its substitutions lexed as code.
    fn template(&mut self) {
        self.bump();
        let mut start = self.position;
        let mut line = self.line;
        while self.position < self.bytes.len() {
            match self.peek(0) {
                b'\\' => {
                    self.bump();
                    self.bump();
                }
                b'`' => break,
                b'$' if self.peek(1) == b'{' => {
                    scan_text(&self.source[start..self.position], line, &mut self.hits);
                    self.bump();
                    self.bump();
                    self.code(true);
                    start = self.position;
                    line = self.line;
                }
                _ => self.bump(),
            }
        }
        let end = self.position.min(self.bytes.len());
        scan_text(&self.source[start..end], line, &mut self.hits);
        self.bump();
        self.previous = b'`';
    }
}

/// The untokenised values in a script's string and template text, and its inline styles.
#[must_use]
pub fn scan_script(source: &str) -> Vec<Hit> {
    let mut lexer = Lexer::new(source);
    lexer.code(false);
    lexer.hits
}

/// `source` with its comments blanked to spaces, newlines kept, so offsets and lines still agree.
fn uncommented_css(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let end = rest[start..]
            .find("*/")
            .map_or(rest.len(), |end| start + end + 2);
        out.extend(
            rest[start..end]
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' }),
        );
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The untokenised values in a stylesheet's declarations.
///
/// The text between two of `{`, `}` and `;` is a declaration when it ends at `;` or `}` and holds
/// a `:`; a piece followed by `{` is a selector or an at-rule prelude and is not read, nor is an
/// at-rule statement (`@import …;`). `@apply` is read as a class list.
#[must_use]
pub fn scan_css(source: &str) -> Vec<Hit> {
    let text = uncommented_css(source);
    let mut hits = Vec::new();
    let mut start = 0;
    for (index, byte) in text.bytes().enumerate() {
        if !matches!(byte, b'{' | b'}' | b';') {
            continue;
        }
        let piece = &text[start..index];
        let trimmed = piece.trim_start();
        let at = start + (piece.len() - trimmed.len());
        let line = line_at(&text, at, 1);
        start = index + 1;
        if byte == b'{' || trimmed.is_empty() {
            continue;
        }
        if let Some(classes) = trimmed.strip_prefix("@apply") {
            scan_text(classes, line, &mut hits);
            continue;
        }
        let Some((property, value)) = trimmed.split_once(':') else {
            continue;
        };
        if property.starts_with('@') {
            continue;
        }
        let value_line = line_at(trimmed, property.len(), line);
        if property.trim() == "z-index"
            && value
                .trim()
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'-')
        {
            hits.push(Hit {
                kind: Kind::ZIndex,
                line: value_line,
                text: value.trim().to_owned(),
            });
        }
        for (_, literal) in colour_literals(value) {
            hits.push(Hit {
                kind: Kind::Colour,
                line: value_line,
                text: literal,
            });
        }
        for (_, literal) in size_literals(value) {
            hits.push(Hit {
                kind: Kind::Size,
                line: value_line,
                text: literal,
            });
        }
    }
    hits
}
