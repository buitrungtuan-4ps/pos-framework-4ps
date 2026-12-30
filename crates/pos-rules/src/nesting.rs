// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How deep a condition's brackets nest, read from its text before it is parsed.
//!
//! The parser descends once per bracket and its frames are large, so the depth is bounded first.
//! The text is read as the `cel` crate's lexer reads it (its `CEL.g4`): a bracket in a string
//! literal or a comment is not a bracket. Where the text stops being CEL (a literal that does not
//! end, a character no token holds, a closing bracket that closes nothing) the parser refuses the
//! condition, but only after reading on from a place this does not try to guess. From there every
//! opening bracket counts and none closes, which is the most the rest could nest.

/// The deepest the brackets of `source` nest, or the most they could where it is not CEL.
pub(crate) fn bracket_depth(source: &str) -> usize {
    let chars: Vec<char> = source.chars().collect();
    let mut closers = Vec::new();
    let mut deepest = 0;
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let next = match c {
            '(' | '[' | '{' => {
                closers.push(match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                });
                deepest = deepest.max(closers.len());
                Some(at + 1)
            }
            ')' | ']' | '}' => (closers.pop() == Some(c)).then_some(at + 1),
            _ => past_token(&chars, at),
        };
        let Some(next) = next else {
            // A closing bracket that closes nothing has taken one off: it is put back.
            let open = closers.len() + usize::from(matches!(c, ')' | ']' | '}'));
            let rest = chars.iter().skip(at);
            return deepest.max(open + rest.filter(|c| matches!(c, '(' | '[' | '{')).count());
        };
        at = next;
    }
    deepest
}

/// The index just past the token at `at`, which is not a bracket; `None` where no token starts.
fn past_token(chars: &[char], at: usize) -> Option<usize> {
    let c = *chars.get(at)?;
    let after = chars.get(at + 1).copied();
    match c {
        '\'' | '"' => past_string(chars, at, false),
        '`' => {
            let end = at
                + 1
                + run(chars, at + 1, |c| {
                    word(c) || matches!(c, '.' | '-' | '/' | ' ')
                });
            (end > at + 1 && chars.get(end) == Some(&'`')).then_some(end + 1)
        }
        '/' if after == Some('/') => Some(at + run(chars, at, |c| c != '\n')),
        '!' | '<' | '>' if after == Some('=') => Some(at + 2),
        '=' | '&' | '|' => (after == Some(c)).then_some(at + 2),
        ' ' | '\t' | '\r' | '\n' | '\u{c}' | '.' | ',' | '-' | '!' | '?' | ':' | '+' | '*'
        | '/' | '%' | '<' | '>' => Some(at + 1),
        _ if word(c) => past_word(chars, at),
        _ => None,
    }
}

/// The index just past the name or number at `at`, with the string literal it is the prefix of.
fn past_word(chars: &[char], at: usize) -> Option<usize> {
    let end = at + run(chars, at, word);
    if !matches!(chars.get(end), Some('\'' | '"')) {
        return Some(end);
    }
    let text = chars.get(at..end)?;
    match text {
        ['r' | 'R'] | ['b' | 'B', 'r' | 'R'] => past_string(chars, end, true),
        // `1r'` is a number and then a raw literal, `1ar'` a name and then a plain one. No CEL
        // has either, so neither is told apart.
        [first, .., 'r' | 'R'] if first.is_ascii_digit() => None,
        _ => Some(end),
    }
}

/// The index just past the string literal opening at `at`, triple-quoted or not; `None` if it does
/// not end, or holds what a literal of its kind may not.
fn past_string(chars: &[char], at: usize, raw: bool) -> Option<usize> {
    let quote = *chars.get(at)?;
    let is_quote = |at: usize| chars.get(at) == Some(&quote);
    let triple = is_quote(at + 1) && is_quote(at + 2);
    let width = if triple { 3 } else { 1 };
    let mut at = at + width;
    loop {
        let c = *chars.get(at)?;
        if (0..width).all(|k| is_quote(at + k)) {
            return Some(at + width);
        } else if c == '\\' && !raw {
            at = past_escape(chars, at + 1)?;
        } else if !triple && matches!(c, '\n' | '\r') {
            return None;
        } else {
            at += 1;
        }
    }
}

/// The index just past the escape whose letter is at `at`; `None` if CEL has no such escape.
fn past_escape(chars: &[char], at: usize) -> Option<usize> {
    let digits = match chars.get(at)? {
        'a' | 'b' | 'f' | 'n' | 'r' | 't' | 'v' | '"' | '\'' | '\\' | '?' | '`' => 0,
        'x' | 'X' => 2,
        'u' => 4,
        'U' => 8,
        '0'..='3' => {
            let octal = chars.get(at + 1..at + 3)?;
            return octal
                .iter()
                .all(|c| matches!(c, '0'..='7'))
                .then_some(at + 3);
        }
        _ => return None,
    };
    let end = at + 1 + digits;
    let hex = chars.get(at + 1..end)?;
    hex.iter().all(char::is_ascii_hexdigit).then_some(end)
}

/// How many characters from `at` on are ones `held` holds.
fn run(chars: &[char], at: usize, held: impl Fn(char) -> bool) -> usize {
    chars.iter().skip(at).take_while(|c| held(**c)).count()
}

/// Whether a name or a number may hold `c`.
fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
