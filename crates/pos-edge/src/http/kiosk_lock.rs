// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A kiosk is locked to its network address
//! ([ADR-0283](../../../../docs/adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
//! decision 2, security finding K2).
//!
//! A kiosk's device token lives in a browser the public touches. Copied to another machine on the
//! store's network, it would act as the kiosk. So the store server remembers, for each device that
//! acts as a kiosk, the address of its first such request since the server started or since the
//! device was bound again, and refuses the kiosk's acts from any other address with `403`
//! `KIOSK_DEVICE_MOVED`.
//!
//! - **Where it is checked:** the kiosk's own sign-in (`POST /api/session/kiosk`) and every request
//!   the kiosk's own record makes (the kiosk gate). A person's code-and-PIN sign-in on the device is
//!   not locked, so a manager can always reach the kiosk to bind it again; it keeps its own
//!   per-person lockout.
//! - **Released** when a person with `admin.device.manage` binds the device to a terminal again
//!   (`POST /api/print/agent`), and by a restart. The next kiosk request locks it to its address
//!   then.
//! - **In memory**, at most [`MAX_LOCKS`] devices. A store has far fewer paired devices; past the
//!   limit a new kiosk is served unlocked and the log says so, rather than locked out.
//! - **No address, no lock.** The address is the TCP peer. A request that carries none (a test
//!   router) is not locked. Behind a proxy every request has the proxy's address, so the lock holds
//!   nothing there; it is a control for the store LAN.
//!
//! The log names the device, never an address.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use axum::extract::ConnectInfo;
use axum::http::{Extensions, StatusCode};
use axum::response::Response;
use pos_proto::ids::DeviceId;

/// The most kiosk devices held at once.
pub(crate) const MAX_LOCKS: usize = 1024;

/// The refusal reason a moved kiosk is told.
pub(crate) const KIOSK_DEVICE_MOVED: &str = "KIOSK_DEVICE_MOVED";

/// Each kiosk device's address, as first seen.
#[derive(Debug, Default)]
pub(crate) struct KioskLock {
    addresses: Mutex<HashMap<DeviceId, IpAddr>>,
}

impl KioskLock {
    /// Whether `device` acting as a kiosk from `address` may go on: locks it to `address` when it
    /// holds no lock, and refuses an address other than the one it is locked to.
    pub(crate) fn admit(&self, device: DeviceId, address: IpAddr) -> bool {
        let Ok(mut addresses) = self.addresses.lock() else {
            // A poisoned lock means another request panicked mid-update; refusing every kiosk would
            // close the store's self-order over it, so the device is served and the log says why.
            tracing::error!(%device, "the kiosk lock could not be read; serving unlocked");
            return true;
        };
        if let Some(locked) = addresses.get(&device) {
            return *locked == address;
        }
        if addresses.len() >= MAX_LOCKS {
            tracing::warn!(%device, "the kiosk lock is full; this kiosk is served unlocked");
            return true;
        }
        addresses.insert(device, address);
        true
    }

    /// Forgets `device`'s address, so its next kiosk request locks it again.
    pub(crate) fn release(&self, device: DeviceId) {
        if let Ok(mut addresses) = self.addresses.lock()
            && addresses.remove(&device).is_some()
        {
            tracing::info!(%device, "a kiosk's address lock was released");
        }
    }
}

/// The TCP peer's address, when the server recorded one.
pub(crate) fn peer(extensions: &Extensions) -> Option<IpAddr> {
    extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip())
}

/// Whether `device`, acting as a kiosk, may go on from where `extensions` says it is.
pub(crate) fn admits(extensions: &Extensions, device: DeviceId) -> bool {
    let (Some(lock), Some(address)) = (
        extensions.get::<std::sync::Arc<KioskLock>>(),
        peer(extensions),
    ) else {
        return true;
    };
    if lock.admit(device, address) {
        return true;
    }
    tracing::warn!(%device, "a kiosk's token was used from another address; refused");
    false
}

/// The `403` a kiosk is told when its token comes from an address other than its own.
pub(crate) fn moved() -> Response {
    super::refusal(
        StatusCode::FORBIDDEN,
        KIOSK_DEVICE_MOVED,
        "this kiosk is locked to another address; a manager binds it again to move it".to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;

    use axum::extract::ConnectInfo;
    use axum::http::Extensions;
    use pos_proto::ids::DeviceId;
    use pos_proto::ulid::Ulid;

    use super::{KioskLock, MAX_LOCKS, admits};

    fn device(n: u128) -> DeviceId {
        DeviceId::new(Ulid::from_u128(n))
    }

    fn at(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 168, 1, last))
    }

    #[test]
    fn a_kiosk_is_locked_to_its_first_address() {
        let lock = KioskLock::default();
        assert!(lock.admit(device(1), at(20)));
        assert!(lock.admit(device(1), at(20)));
        assert!(
            !lock.admit(device(1), at(99)),
            "the copied token is refused"
        );
        assert!(
            lock.admit(device(2), at(99)),
            "another kiosk has its own lock"
        );
    }

    #[test]
    fn binding_again_releases_the_lock() {
        let lock = KioskLock::default();
        assert!(lock.admit(device(1), at(20)));
        lock.release(device(1));
        assert!(
            lock.admit(device(1), at(21)),
            "locked again to the new address"
        );
        assert!(!lock.admit(device(1), at(20)));
    }

    #[test]
    fn past_its_limit_a_new_kiosk_is_served_unlocked() {
        let lock = KioskLock::default();
        for n in 0..MAX_LOCKS {
            assert!(lock.admit(device(n as u128), at(1)));
        }
        let extra = device(u128::MAX);
        assert!(lock.admit(extra, at(1)));
        assert!(lock.admit(extra, at(2)), "not held, so not refused");
        assert!(!lock.admit(device(0), at(2)), "the ones held stay held");
    }

    #[test]
    fn without_an_address_or_a_lock_nothing_is_refused() {
        let mut extensions = Extensions::new();
        assert!(admits(&extensions, device(1)));
        extensions.insert(Arc::new(KioskLock::default()));
        assert!(admits(&extensions, device(1)), "no peer address");
        extensions.insert(ConnectInfo(SocketAddr::new(at(20), 50_000)));
        assert!(admits(&extensions, device(1)));
        let mut moved = Extensions::new();
        moved.insert(Arc::clone(
            extensions.get::<Arc<KioskLock>>().expect("the lock"),
        ));
        moved.insert(ConnectInfo(SocketAddr::new(at(99), 50_000)));
        assert!(!admits(&moved, device(1)));
    }
}
