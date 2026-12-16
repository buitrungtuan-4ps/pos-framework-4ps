// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How much room the store's database has left
//! ([ADR-0284](../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)
//! decision 1).
//!
//! A store server whose disk fills stops committing sales: SQLite refuses the write while a guest
//! waits. The heartbeat carries this reading so the cloud can warn days before. Two numbers about
//! a volume, and nothing else: no path, no file name.
//!
//! Read with `statvfs` on Linux and macOS (`rustix`) and `GetDiskFreeSpaceExW` on Windows (the
//! `windows-protect` adapter, the one crate where FFI is allowed). A read that fails answers
//! `None` and the heartbeat says nothing, rather than a guess. The calls touch the file system, so
//! callers run [`read`] off the async workers.

use std::path::Path;

/// The volume holding the store's database: bytes this process may still write, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Bytes free to this process (on Unix, what an unprivileged writer may still use).
    pub free_bytes: u64,
    /// The volume's size in bytes.
    pub total_bytes: u64,
}

/// The room left on the volume that holds `dir`, or `None` if it could not be read.
#[must_use]
pub fn read(dir: &Path) -> Option<DiskSpace> {
    match platform_read(dir) {
        Ok(space) if space.total_bytes > 0 => Some(space),
        Ok(_) => None,
        Err(error) => {
            tracing::warn!(%error, "could not read the free disk space; the heartbeat says nothing about it");
            None
        }
    }
}

#[cfg(unix)]
fn platform_read(dir: &Path) -> Result<DiskSpace, String> {
    let stats = rustix::fs::statvfs(dir).map_err(|error| error.to_string())?;
    Ok(DiskSpace {
        free_bytes: stats.f_bavail.saturating_mul(stats.f_frsize),
        total_bytes: stats.f_blocks.saturating_mul(stats.f_frsize),
    })
}

#[cfg(windows)]
fn platform_read(dir: &Path) -> Result<DiskSpace, String> {
    let (free_bytes, total_bytes) =
        windows_protect::disk_space(dir).map_err(|error| error.to_string())?;
    Ok(DiskSpace {
        free_bytes,
        total_bytes,
    })
}

#[cfg(not(any(unix, windows)))]
fn platform_read(_dir: &Path) -> Result<DiskSpace, String> {
    Err("this platform has no disk reading".to_owned())
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn the_working_directory_s_volume_has_a_size_and_no_more_free_than_that() {
        let space = read(std::path::Path::new(".")).expect("the volume this test runs on reads");
        assert!(space.total_bytes > 0);
        assert!(space.free_bytes <= space.total_bytes);
    }

    /// The heartbeat body carries the reading as two counts under `disk`, and nothing when the
    /// source did not look (ADR-0284).
    #[test]
    fn the_heartbeat_body_carries_two_counts_or_nothing() {
        let mut report = crate::heartbeat_client::HeartbeatReport::default();
        let mut fields = serde_json::Map::new();
        crate::heartbeat_client::insert_delivery_fields(&mut fields, &report);
        assert!(!fields.contains_key("disk"), "did not look, says nothing");
        report.disk = Some(super::DiskSpace {
            free_bytes: 5,
            total_bytes: 64,
        });
        crate::heartbeat_client::insert_delivery_fields(&mut fields, &report);
        assert_eq!(
            fields.get("disk"),
            Some(&serde_json::json!({ "free_bytes": 5, "total_bytes": 64 }))
        );
    }

    #[test]
    fn a_path_that_is_not_there_reads_nothing() {
        assert_eq!(read(std::path::Path::new("/no/such/directory/here")), None);
    }
}
