//! `pos-cloud keys rotate table-token`: a `cloud.toml` secret rotated by the deployer, with an
//! overlap
//! ([ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rule 3).
//!
//! Draws 32 random bytes, writes them as the new `table_token_secret`, keeps the old one as
//! `table_token_secret_previous` until the overlap ends, and replaces the file atomically with the
//! same permissions. New QR codes are signed with the new secret once `pos_cloud` restarts; codes
//! already printed keep working until the overlap ends. No value is printed.

use core::fmt::Write as _;
use std::io::Write as _;

use pos_cloud::clock::SystemClock;
use pos_cloud::keys::rotate_config::{self, TABLE_TOKEN_OVERLAP_DAYS};
use pos_proto::determinism::ClockSource as _;

const USAGE: &str = "usage: pos-cloud keys rotate table-token [--overlap-days <days>]";

/// Whether `pos-cloud keys rotate …` names a key this module rotates.
pub(crate) fn handles(args: &[String]) -> bool {
    args.first().map(String::as_str) == Some("table-token")
}

/// `pos-cloud keys rotate table-token [--overlap-days <days>]`.
pub(crate) fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let overlap_days = match args.iter().position(|arg| arg == "--overlap-days") {
        Some(at) => args
            .get(at.saturating_add(1))
            .ok_or(USAGE)?
            .parse::<u32>()
            .ok()
            .filter(|days| (1..=365).contains(days))
            .ok_or("--overlap-days must be 1 to 365")?,
        None => TABLE_TOKEN_OVERLAP_DAYS,
    };
    let path = std::env::var("POS_CLOUD_CONFIG")
        .map_err(|_| "POS_CLOUD_CONFIG must name a configuration file")?;
    let before = std::fs::read_to_string(&path)?;
    let mut bytes = zeroize::Zeroizing::new([0_u8; 32]);
    getrandom::fill(bytes.as_mut_slice())
        .map_err(|_error| "the operating system gave no randomness")?;
    let mut secret = zeroize::Zeroizing::new(String::with_capacity(64));
    for byte in bytes.iter() {
        let _ = write!(secret, "{byte:02x}");
    }
    let now_ms = SystemClock.now().as_milliseconds_since_epoch();
    let after = rotate_config::rotate_table_token(&before, &secret, now_ms, overlap_days)?;
    replace_file(std::path::Path::new(&path), after.as_bytes())?;
    writeln!(
        std::io::stdout().lock(),
        "table_token_secret rotated (K8). Restart pos_cloud, then print new table QR codes in the \
         console within {overlap_days} days: codes printed before today stop working after that. \
         Make a new key bundle (pos-cloud keys bundle)."
    )?;
    Ok(())
}

/// Writes `bytes` beside `path` and renames over it, keeping the file's owner and permissions.
fn replace_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let metadata = std::fs::metadata(path)?;
    let permissions = metadata.permissions();
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".rotating");
    let temporary = std::path::PathBuf::from(temporary);
    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        std::fs::set_permissions(&temporary, permissions)?;
        // The file belongs to the app container's uid (bootstrap chowns it); a rotation run as root
        // must hand it back, or pos_cloud could not read its own configuration.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            std::os::unix::fs::chown(&temporary, Some(metadata.uid()), Some(metadata.gid()))?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&temporary, path)
}
