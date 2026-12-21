//! `pos-cloud keys bundle` and `pos-cloud keys bundle-open`: the deployer's key bundle on the
//! command line
//! ([ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rule 2).
//!
//! `bundle --out <file.pkb> [--store-lan-root] <file>...` seals the named secret files (run from the
//! host's `secrets/` directory, so the names are relative), and with `--store-lan-root` the
//! deployment's store-LAN root and its private key, read from the database and opened with the
//! environment key (ADR-0281, key K21), under a new recovery passphrase, writes the bundle and a
//! recovery sheet beside it, and shows the passphrase **once** on the terminal. The sheet lists the
//! files and the keys' fingerprints, never a value and never the passphrase: the deployer writes the
//! passphrase on it by hand, or keeps it in their password manager.
//!
//! `bundle-open <file.pkb> --to <directory>` reads the passphrase from standard input and restores
//! every file into an empty or new directory, mode 0600 on Unix. It never overwrites a file.
//!
//! Output goes to the terminal through `std::io::stdout`, never through `tracing`: a passphrase
//! must not land in a log.

use core::fmt::Write as _;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};

use pos_cloud::clock::SystemClock;
use pos_cloud::keys::bundle::{self, Bundle, BundleFile};
use pos_cloud::keys::inventory;
use pos_proto::determinism::ClockSource as _;
use sha2::{Digest as _, Sha256};

/// The flag that adds the store-LAN root to a bundle.
pub(crate) const STORE_LAN_ROOT_FLAG: &str = "--store-lan-root";

const USAGE: &str = "usage: pos-cloud keys bundle --out <file.pkb> [--store-lan-root] <secret file>...\n\
       pos-cloud keys bundle-open <file.pkb> --to <directory>";

/// `pos-cloud keys bundle --out <file.pkb> [--store-lan-root] <file>...`, with `extra` the files
/// read from elsewhere than the directory (the store-LAN root).
pub(crate) fn write(
    args: &[String],
    extra: Vec<BundleFile>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut out_path = None;
    let mut names = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--out" {
            out_path = rest.next().map(PathBuf::from);
        } else if arg == STORE_LAN_ROOT_FLAG {
            // Read by the caller, which hands the files over in `extra`.
        } else {
            names.push(arg.clone());
        }
    }
    let out_path = out_path.ok_or(USAGE)?;
    if names.is_empty() && extra.is_empty() {
        return Err(USAGE.into());
    }
    if out_path.exists() {
        return Err(format!(
            "{} exists; a bundle is never overwritten",
            out_path.display()
        )
        .into());
    }
    let mut files = Vec::with_capacity(names.len());
    for name in &names {
        let contents = std::fs::read(name).map_err(|error| format!("{name}: {error}"))?;
        files.push(BundleFile {
            name: name.trim_start_matches("./").to_owned(),
            contents,
        });
    }
    files.extend(extra);
    let created_time = SystemClock.now().as_milliseconds_since_epoch();
    let sealed_bundle = Bundle {
        created_time,
        files,
    };
    let passphrase = bundle::new_passphrase()?;
    let sealed = bundle::seal(&sealed_bundle, &passphrase)?;
    write_private(&out_path, &sealed)?;
    let sheet_path = sheet_path(&out_path);
    write_private(&sheet_path, sheet(&sealed_bundle, &sealed).as_bytes())?;
    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "Key bundle written: {}\nRecovery sheet:     {}\n\n\
         RECOVERY PASSPHRASE (shown once, not stored anywhere):\n\n    {}\n\n\
         Write it on the recovery sheet or keep it in your password manager. Keep the bundle off\n\
         this host as well (an encrypted USB key or your own storage). Without the passphrase the\n\
         bundle cannot be opened by anyone.",
        out_path.display(),
        sheet_path.display(),
        passphrase.as_str(),
    )?;
    Ok(())
}

/// `pos-cloud keys bundle-open <file.pkb> --to <directory>`, the passphrase on standard input.
pub(crate) fn restore(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let path = args
        .first()
        .filter(|arg| !arg.starts_with("--"))
        .ok_or(USAGE)?;
    let target = args
        .iter()
        .position(|arg| arg == "--to")
        .and_then(|at| args.get(at.saturating_add(1)))
        .map(PathBuf::from)
        .ok_or(USAGE)?;
    let bytes = std::fs::read(path)?;
    let mut line = zeroize::Zeroizing::new(String::new());
    std::io::stdin().lock().read_line(&mut line)?;
    let opened = bundle::open(&bytes, &line)?;
    std::fs::create_dir_all(&target)?;
    for file in &opened.files {
        let destination = target.join(&file.name);
        if destination.exists() {
            return Err(format!(
                "{} exists; nothing past it was restored",
                destination.display()
            )
            .into());
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_private(&destination, &file.contents)?;
    }
    writeln!(
        std::io::stdout().lock(),
        "restored {} file(s) into {}",
        opened.files.len(),
        target.display()
    )?;
    Ok(())
}

fn sheet_path(bundle_path: &Path) -> PathBuf {
    let mut name = bundle_path.as_os_str().to_owned();
    name.push(".sheet.txt");
    PathBuf::from(name)
}

/// The recovery sheet: what the bundle holds and how to check it, never a value.
fn sheet(contents: &Bundle, sealed: &[u8]) -> String {
    let digest = Sha256::digest(sealed);
    let mut bundle_fingerprint = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        let _ = write!(bundle_fingerprint, "{byte:02x}");
    }
    let mut out = format!(
        "POS key bundle: recovery sheet (ADR-0280)\n\
         ==========================================\n\n\
         Bundle fingerprint (SHA-256, first 8 bytes): {bundle_fingerprint}\n\
         Created (Unix ms): {}\n\n\
         Recovery passphrase (write by hand):\n\n    ____-____-____-____-____-____-____-____\n\n\
         Files in the bundle:\n",
        contents.created_time
    );
    for file in &contents.files {
        let _ = writeln!(
            out,
            "  {:<32} {}",
            file.name,
            inventory::fingerprint(&file.name, &file.contents)
        );
        if file.name.ends_with("cloud.toml")
            && let Ok(text) = std::str::from_utf8(&file.contents)
            && let Ok(statuses) = inventory::status(text)
        {
            out.push_str("\nKeys in cloud.toml:\n");
            out.push_str(&inventory::render(&statuses));
            out.push('\n');
        }
    }
    out.push_str(
        "\nTo restore onto a new host:\n  \
         pos-cloud keys bundle-open <bundle.pkb> --to secrets/   (type the passphrase)\n\n\
         Keep this sheet and the passphrase apart from the bundle file.\n",
    );
    out
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_lists_files_and_fingerprints_but_no_value() {
        let contents = Bundle {
            created_time: 1,
            files: vec![BundleFile {
                name: "cloud.toml".to_owned(),
                contents: b"table_token_secret = \"throwaway-sheet-test\"\n".to_vec(),
            }],
        };
        let rendered = sheet(&contents, b"sealed");
        assert!(rendered.contains("cloud.toml"));
        assert!(rendered.contains("K8"));
        assert!(!rendered.contains("throwaway-sheet-test"));
    }

    #[test]
    fn the_sheet_sits_beside_the_bundle() {
        assert_eq!(
            sheet_path(Path::new("/srv/key-bundle-2026-12-16.pkb")),
            PathBuf::from("/srv/key-bundle-2026-12-16.pkb.sheet.txt")
        );
    }
}
