// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which paired devices reach the store server over HTTP and which over HTTPS
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 5): the heartbeat reports the two counts, so the console can say how many devices a
//! store would strand if it moved to `REQUIRED`.
//!
//! Each request a paired device makes is noted with the transport it came over: the device's id
//! (never a person's) and the time. A device counts once, by the transport it used last, if it was
//! seen within [`SEEN_WITHIN_MS`]. The record is bounded; the device seen longest ago goes first.

use std::collections::HashMap;
use std::sync::Mutex;

use pos_proto::ids::DeviceId;

/// How recently a device must have been seen to count: a day, so a till used only at lunch counts.
pub const SEEN_WITHIN_MS: i64 = 24 * 60 * 60 * 1000;
/// The most devices remembered.
const DEVICES_MAX: usize = 1024;

/// The transport a request came over, placed in its extensions by the listener's layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// Plain HTTP.
    Http,
    /// HTTPS under the store's root.
    Https,
}

/// The devices seen, by the transport each used last.
#[derive(Debug, Default)]
pub struct DeviceTransports {
    seen: Mutex<HashMap<DeviceId, (Transport, i64)>>,
}

impl DeviceTransports {
    /// Notes that `device` reached the store server over `transport` at `now_ms`.
    pub fn note(&self, device: DeviceId, transport: Transport, now_ms: i64) {
        let mut seen = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.len() >= DEVICES_MAX && !seen.contains_key(&device) {
            let oldest = seen
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(device, _)| *device);
            if let Some(oldest) = oldest {
                seen.remove(&oldest);
            }
        }
        seen.insert(device, (transport, now_ms));
    }

    /// How many devices seen within [`SEEN_WITHIN_MS`] of `now_ms` last used HTTP, and HTTPS.
    #[must_use]
    pub fn counts(&self, now_ms: i64) -> (u32, u32) {
        let seen = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.values()
            .filter(|(_, at)| now_ms.saturating_sub(*at) <= SEEN_WITHIN_MS)
            .fold((0, 0), |(http, https), (transport, _)| match transport {
                Transport::Http => (http.saturating_add(1), https),
                Transport::Https => (http, https.saturating_add(1)),
            })
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::ulid::Ulid;

    use super::*;

    fn device(n: u128) -> DeviceId {
        DeviceId::new(Ulid::from_u128(n))
    }

    #[test]
    fn a_device_counts_once_by_its_last_transport_within_a_day() {
        let seen = DeviceTransports::default();
        seen.note(device(1), Transport::Http, 0);
        seen.note(device(2), Transport::Http, 0);
        seen.note(device(2), Transport::Https, 10);
        seen.note(device(3), Transport::Https, 10);
        assert_eq!(seen.counts(10), (1, 2));
        assert_eq!(seen.counts(SEEN_WITHIN_MS + 5), (0, 2), "device 1 aged out");
    }

    #[test]
    fn the_record_is_bounded() {
        let seen = DeviceTransports::default();
        for n in 0..2000 {
            seen.note(device(n), Transport::Http, i64::try_from(n).unwrap_or(0));
        }
        let (http, https) = seen.counts(2000);
        assert_eq!(http, 1024);
        assert_eq!(https, 0);
    }
}
