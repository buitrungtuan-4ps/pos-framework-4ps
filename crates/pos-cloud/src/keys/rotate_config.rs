//! Rotating a secret that lives in `cloud.toml`, with an overlap
//! ([ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rule 3).
//!
//! The file is edited as text, not re-serialised, so the deployer's comments, order and every other
//! key stay exactly as they were: only the named top-level lines are removed and the new ones are
//! written just before the first `[table]` header (or at the end of a file that has none). A value
//! is written as a TOML basic string; the secrets this module writes are hexadecimal, so no escaping
//! is ever needed, and a value that would need it is refused rather than escaped.

/// The overlap a table-token rotation gives by default: long enough to reprint every table's code.
pub const TABLE_TOKEN_OVERLAP_DAYS: u32 = 30;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Why a rotation could not be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RotateError {
    /// The file is not TOML.
    #[error("cloud.toml is not valid TOML")]
    NotToml,
    /// The secret being rotated is not set, so there is nothing to keep as the previous one.
    #[error("{0} is not set in cloud.toml; bootstrap.sh mints it on a first deploy")]
    NotSet(&'static str),
    /// A value would need escaping inside a TOML string.
    #[error("a value is not plain text")]
    Unsafe,
}

/// `cloud_toml` with each `(key, value)` set at the top level: `Some` writes the line, `None`
/// removes it. Keys inside a table are never touched.
///
/// # Errors
///
/// [`RotateError::Unsafe`] when a value holds a quote, a backslash or a control character.
pub fn set_top_level(
    cloud_toml: &str,
    changes: &[(&str, Option<String>)],
) -> Result<String, RotateError> {
    if changes.iter().any(|(_, value)| {
        value.as_deref().is_some_and(|text| {
            text.chars()
                .any(|c| c == '"' || c == '\\' || c.is_control())
        })
    }) {
        return Err(RotateError::Unsafe);
    }
    let mut out = String::with_capacity(cloud_toml.len().saturating_add(256));
    let mut written = false;
    let mut in_table = false;
    let new_lines = || {
        let mut lines = String::new();
        for (key, value) in changes {
            if let Some(value) = value {
                lines.push_str(key);
                lines.push_str(" = \"");
                lines.push_str(value);
                lines.push_str("\"\n");
            }
        }
        lines
    };
    for line in cloud_toml.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if !in_table && trimmed.starts_with('[') {
            in_table = true;
            out.push_str(&new_lines());
            out.push('\n');
            written = true;
        }
        let is_changed = !in_table
            && changes.iter().any(|(key, _)| {
                trimmed
                    .strip_prefix(key)
                    .is_some_and(|rest| rest.trim_start().starts_with('='))
            });
        if !is_changed {
            out.push_str(line);
        }
    }
    if !written {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&new_lines());
    }
    Ok(out)
}

/// The file after rotating `table_token_secret` to `new_secret`: the old value becomes
/// `table_token_secret_previous`, accepted for `overlap_days` from `now_ms`.
///
/// # Errors
///
/// [`RotateError::NotToml`], [`RotateError::NotSet`] when there is no current secret, and
/// [`RotateError::Unsafe`] as [`set_top_level`].
pub fn rotate_table_token(
    cloud_toml: &str,
    new_secret: &str,
    now_ms: i64,
    overlap_days: u32,
) -> Result<String, RotateError> {
    let table: toml::Table = cloud_toml.parse().map_err(|_error| RotateError::NotToml)?;
    let current = table
        .get("table_token_secret")
        .and_then(toml::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or(RotateError::NotSet("table_token_secret"))?
        .trim()
        .to_owned();
    let until = now_ms.saturating_add(DAY_MS.saturating_mul(i64::from(overlap_days)));
    set_top_level(
        cloud_toml,
        &[
            ("table_token_secret", Some(new_secret.to_owned())),
            ("table_token_secret_previous", Some(current)),
            ("table_token_secret_previous_until_time", None),
        ],
    )
    .map(|text| {
        // An integer, not a string: written after the strings so the line format stays one rule.
        insert_integer(&text, "table_token_secret_previous_until_time", until)
    })
}

/// Writes `key = value` right after the `table_token_secret_previous` line.
fn insert_integer(text: &str, key: &str, value: i64) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(64));
    let mut done = false;
    for line in text.split_inclusive('\n') {
        out.push_str(line);
        if !done && line.starts_with("table_token_secret_previous = ") {
            out.push_str(key);
            out.push_str(" = ");
            out.push_str(&value.to_string());
            out.push('\n');
            done = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# my deployment\nbind = \"0.0.0.0:8080\"\ntable_token_secret = \"aaaa\"\n\
        table_token_secret_previous = \"older\"\n\n[metrics]\ntable_token_secret = \"not-top-level\"\n";

    #[test]
    fn rotating_keeps_the_old_secret_as_previous_with_an_end() -> Result<(), RotateError> {
        let rotated = rotate_table_token(FILE, "bbbb", 1_000, 30)?;
        let table: toml::Table = rotated.parse().map_err(|_error| RotateError::NotToml)?;
        assert_eq!(
            table
                .get("table_token_secret")
                .and_then(toml::Value::as_str),
            Some("bbbb")
        );
        assert_eq!(
            table
                .get("table_token_secret_previous")
                .and_then(toml::Value::as_str),
            Some("aaaa")
        );
        assert_eq!(
            table
                .get("table_token_secret_previous_until_time")
                .and_then(toml::Value::as_integer),
            Some(1_000 + 30 * DAY_MS)
        );
        Ok(())
    }

    #[test]
    fn comments_order_and_tables_are_left_alone() -> Result<(), RotateError> {
        let rotated = rotate_table_token(FILE, "bbbb", 0, 1)?;
        assert!(rotated.starts_with("# my deployment\nbind = \"0.0.0.0:8080\"\n"));
        assert!(rotated.contains("[metrics]\ntable_token_secret = \"not-top-level\"\n"));
        assert!(!rotated.contains("older"));
        Ok(())
    }

    #[test]
    fn a_file_without_tables_gets_the_lines_at_the_end() -> Result<(), RotateError> {
        let rotated = rotate_table_token("table_token_secret = \"aaaa\"", "bbbb", 0, 1)?;
        let table: toml::Table = rotated.parse().map_err(|_error| RotateError::NotToml)?;
        assert_eq!(table.len(), 3);
        Ok(())
    }

    #[test]
    fn nothing_to_rotate_and_unsafe_values_are_refused() {
        assert_eq!(
            rotate_table_token("bind = \"x\"\n", "bbbb", 0, 1),
            Err(RotateError::NotSet("table_token_secret"))
        );
        assert_eq!(
            rotate_table_token(FILE, "bad\"value", 0, 1),
            Err(RotateError::Unsafe)
        );
    }
}
