//! How much room the volume holding a path has, for the store server's heartbeat
//! ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)
//! decision 1).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

use crate::ProtectError;

/// The bytes free to this process and the volume's size, for the volume that holds `path`.
///
/// # Errors
///
/// [`ProtectError`] naming `GetDiskFreeSpaceExW` and the Windows error code.
pub fn disk_space(path: &Path) -> Result<(u64, u64), ProtectError> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available: u64 = 0;
    let mut total: u64 = 0;
    // SAFETY: `wide` is a NUL-terminated path that outlives the call. `available` and `total` are
    // valid places for the two counts the call writes; the third count is not asked for, which the
    // API allows by a null pointer.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut available,
            &raw mut total,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        // SAFETY: reads the calling thread's last-error value; no memory is involved.
        return Err(ProtectError::new("GetDiskFreeSpaceExW", unsafe {
            GetLastError()
        }));
    }
    Ok((available, total))
}
