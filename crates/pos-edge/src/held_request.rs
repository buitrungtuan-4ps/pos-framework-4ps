// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The config wake on the order request this store holds open
//! ([ADR-0376](../../../docs/adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)).
//!
//! Every order pull says which configuration version the store was last *told* of, and the cloud ends
//! it as soon as there is another. This is the store's side of that: what the next pull says, and what
//! each answer meant, as the [`StoreWake`] the config loop listens on.
//!
//! Told, not applied: a version this store cannot apply is announced once, and the poll tries it
//! again, so the pull never turns into a loop.
//!
//! Only the newest version matters, so nothing is queued: versions announced before the config loop
//! listens again are one wake, naming the last of them.

use core::time::Duration;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pos_ports::store_wake::{StoreWake, WakeSignal};
use pos_ports::{PortError, PortName};
use pos_proto::ids::ConfigVersionId;
use pos_proto::wake::ConfigWake;
use tokio::sync::Notify;

/// The query parameter in which a pull says which version the store was last told of. The cloud spells it
/// the same (`pos_cloud::relay`), as it does [`CONFIG_VERSION_HEADER`].
const TOLD_CONFIG_VERSION_PARAMETER: &str = "told_config_version_id";

/// The response header in which the cloud names the store's newest version, empty for none.
pub(crate) const CONFIG_VERSION_HEADER: &str = "pos-config-version-id";

/// What the config loop has yet to hear, and what the next pull says.
#[derive(Debug, Default)]
struct State {
    /// The version the cloud last named to this store.
    told: Option<ConfigVersionId>,
    /// Whether the last pull was answered by a cloud that names versions.
    connected: bool,
    /// The config loop has yet to hear that it was, or that it no longer is.
    say_connected: bool,
    say_lost: bool,
    /// The newest version the config loop has yet to hear of.
    wake: Option<ConfigWake>,
}

impl State {
    /// The next thing the config loop hears, oldest cause first.
    fn next(&mut self) -> Option<Result<WakeSignal, PortError>> {
        if core::mem::take(&mut self.say_lost) {
            return Some(Err(PortError::unavailable(
                PortName::StoreWake,
                "the order request is not being answered",
            )));
        }
        if core::mem::take(&mut self.say_connected) {
            return Some(Ok(WakeSignal::Connected));
        }
        self.wake
            .take()
            .map(|wake| Ok(WakeSignal::Wake(Some(wake))))
    }
}

/// The held order request, shared by the transport that makes it and the config loop that listens.
#[derive(Debug, Clone, Default)]
pub struct HeldRequest {
    state: Arc<Mutex<State>>,
    heard: Arc<Notify>,
}

impl HeldRequest {
    /// For a store that runs `held`, which it need not be told of again.
    #[must_use]
    pub fn new(held: Option<ConfigVersionId>) -> Self {
        let request = Self::default();
        request.lock().told = held;
        request
    }

    /// The pull's query: the version this store was last told of, empty for none.
    #[must_use]
    pub fn query(&self) -> String {
        let told = self
            .lock()
            .told
            .map_or_else(String::new, |told| told.to_string());
        format!("{TOLD_CONFIG_VERSION_PARAMETER}={told}")
    }

    /// A pull was answered, naming `newest`: empty when nothing was published to this store, `None`
    /// from a cloud that names no version, on which the store keeps its poll.
    pub fn answered(&self, newest: Option<&str>) {
        let Some(newest) = newest else {
            return self.lost();
        };
        let mut state = self.lock();
        if !state.connected {
            state.connected = true;
            state.say_lost = false;
            state.say_connected = true;
            tracing::info!(
                "the cloud names this store's newest configuration on its order request: a publish reaches it at once"
            );
        }
        if let Ok(version) = newest.parse::<ConfigVersionId>()
            && state.told != Some(version)
        {
            state.told = Some(version);
            state.wake = Some(ConfigWake {
                config_version_id: version,
            });
        }
        drop(state);
        self.heard.notify_one();
    }

    /// A pull failed. Said to the config loop once, until one is answered again.
    pub fn lost(&self) {
        let mut state = self.lock();
        if !state.connected {
            return;
        }
        state.connected = false;
        state.say_connected = false;
        state.say_lost = true;
        drop(state);
        self.heard.notify_one();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl StoreWake for HeldRequest {
    async fn next_signal(&self, within: Duration) -> Result<Option<WakeSignal>, PortError> {
        let hears = async {
            loop {
                let next = self.lock().next();
                match next {
                    Some(signal) => return signal,
                    None => self.heard.notified().await,
                }
            }
        };
        match tokio::time::timeout(within, hears).await {
            Ok(signal) => signal.map(Some),
            Err(_elapsed) => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HeldRequest;
    use core::time::Duration;
    use pos_ports::store_wake::{StoreWake as _, WakeSignal};
    use pos_proto::ids::ConfigVersionId;
    use pos_proto::ulid::Ulid;

    const SOON: Duration = Duration::from_millis(20);

    fn version(n: u128) -> ConfigVersionId {
        ConfigVersionId::new(Ulid::from_u128(n))
    }

    #[tokio::test]
    async fn the_next_pull_says_what_the_store_was_told_and_a_version_is_announced_once() {
        let held = HeldRequest::new(Some(version(1)));
        assert_eq!(
            held.query(),
            format!("told_config_version_id={}", version(1))
        );
        held.answered(Some(&version(1).to_string()));
        assert_eq!(
            held.next_signal(SOON).await.expect("connected"),
            Some(WakeSignal::Connected)
        );
        assert_eq!(
            held.next_signal(SOON).await.expect("quiet"),
            None,
            "the version it runs is no news"
        );

        // Three answers before the loop listens again are one wake, for the newest.
        for n in [2, 3, 3] {
            held.answered(Some(&version(n).to_string()));
        }
        assert_eq!(
            held.query(),
            format!("told_config_version_id={}", version(3))
        );
        let Some(WakeSignal::Wake(Some(wake))) = held.next_signal(SOON).await.expect("a wake")
        else {
            panic!("a wake");
        };
        assert_eq!(wake.config_version_id, version(3));
        assert_eq!(held.next_signal(SOON).await.expect("quiet"), None);
    }

    #[tokio::test]
    async fn a_request_that_fails_is_said_once_and_an_older_cloud_leaves_the_poll() {
        let held = HeldRequest::new(None);
        assert_eq!(held.query(), "told_config_version_id=");
        held.answered(None);
        assert_eq!(
            held.next_signal(SOON).await.expect("nothing to say"),
            None,
            "a cloud that names no version is not a wake"
        );
        held.answered(Some(""));
        assert!(
            held.next_signal(SOON)
                .await
                .is_ok_and(|heard| heard.is_some())
        );
        held.lost();
        held.lost();
        assert!(held.next_signal(SOON).await.is_err());
        assert_eq!(held.next_signal(SOON).await.expect("said once"), None);
    }
}
