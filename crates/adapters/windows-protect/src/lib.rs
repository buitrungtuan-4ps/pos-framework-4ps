//! Windows' own protection for a store box's state
//! ([ADR-0174](../../../../docs/adr/0174-a-windows-store-keeps-its-state-to-its-own-service.md)).
//!
//! **DPAPI, in machine scope.** [`protect_for_machine`] encrypts bytes so that only this machine
//! can decrypt them, and [`unprotect`] decrypts them again. The edge's vault key is kept this way
//! on Windows (`key-vault-keyring`): a copied disk or backup cannot open it, and the `data\`
//! directory's ACL keeps every other local account from reading the file it is in.
//!
//! **Who may read the state.** [`access::readers`] judges a directory's access-control list:
//! SYSTEM, the Administrators group and the store server's own account may read it, and nobody
//! else. [`dir_readers`] reads a real list on Windows; the judgement itself is tested everywhere.
//!
//! **How much room the state's volume has.** [`disk_space`] answers the bytes free and the
//! volume's size for the store server's heartbeat
//! ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)).
//!
//! **The one place FFI is allowed.** This crate is the adapter the workspace lint table reserves
//! for it: `unsafe_code` is lifted here, on Windows only, and nowhere else. Every `unsafe` block is
//! as small as the call it makes and says why it is sound. On every other platform the crate holds
//! only [`ProtectError`] and the judgement in [`access`], so a Linux build compiles no FFI.

#![cfg_attr(
    windows,
    expect(
        unsafe_code,
        reason = "FFI to DPAPI (CryptProtectData, CryptUnprotectData), ADR-0174, and to \
                  GetDiskFreeSpaceExW, ADR-0284"
    )
)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::fmt;

pub mod access;
#[cfg(windows)]
mod acl;
#[cfg(windows)]
mod disk;
#[cfg(windows)]
mod dpapi;

#[cfg(windows)]
pub use acl::dir_readers;
#[cfg(windows)]
pub use disk::disk_space;
#[cfg(windows)]
pub use dpapi::{protect_for_machine, unprotect};

/// Why DPAPI refused, as the call and the Windows error code. Never carries the bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectError {
    call: &'static str,
    code: u32,
}

impl ProtectError {
    /// A failure of `call`, with the code `GetLastError` reported.
    #[must_use]
    pub const fn new(call: &'static str, code: u32) -> Self {
        Self { call, code }
    }

    /// The Windows error code.
    #[must_use]
    pub const fn code(&self) -> u32 {
        self.code
    }
}

impl fmt::Display for ProtectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed with Windows error {}", self.call, self.code)
    }
}

impl std::error::Error for ProtectError {}

#[cfg(test)]
mod tests {
    use super::ProtectError;

    #[test]
    fn an_error_names_the_call_and_the_code_and_nothing_else() {
        let error = ProtectError::new("CryptUnprotectData", 13);
        assert_eq!(
            error.to_string(),
            "CryptUnprotectData failed with Windows error 13"
        );
        assert_eq!(error.code(), 13);
    }
}
