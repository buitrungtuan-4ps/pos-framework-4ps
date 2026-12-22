// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The trust step's facts (ADR-0281 decision 3): whether a device paired over HTTP is asked to
//! trust its store's root, and the root pinned for an HTTPS origin. What the step does with the
//! app's windows and state is in [`crate::station`]; the root itself is [`crate::store_root`].

use serde::Serialize;

use crate::address::EdgeOrigin;
use crate::edge::EdgeClient;
use crate::store_root::{self, PinnedRoot, RootError, StoreTrust};
use crate::vault;

/// The store's root hashed to something other than what the store server said (ADR-0281): someone
/// may be between this computer and the store server. Nothing is trusted, and nothing opens.
pub(crate) const NOTICE_ROOT_MISMATCH: &str = "connect.error.root_mismatch";

/// The trust step, waiting on the person (ADR-0281 decision 3): the HTTP pairing it came from, the
/// root this device hashed, and the HTTPS origin it leads to.
#[derive(Clone)]
pub(crate) struct PendingTrust {
    pub(crate) http_origin: EdgeOrigin,
    pub(crate) https_origin: EdgeOrigin,
    pub(crate) token: String,
    pub(crate) saved: bool,
    pub(crate) root: PinnedRoot,
    pub(crate) required: bool,
}

impl core::fmt::Debug for PendingTrust {
    /// Redacts the token.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PendingTrust")
            .field("http_origin", &self.http_origin)
            .field("https_origin", &self.https_origin)
            .field("token", &"<redacted>")
            .field("required", &self.required)
            .finish_non_exhaustive()
    }
}

/// What the connect page shows for the trust step: the fingerprint this device computed, and
/// whether the store still accepts HTTP.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct TrustOffer {
    pub(crate) fingerprint: String,
    pub(crate) required: bool,
}

/// The trust step for a device paired over HTTP with `origin`, or `None` when its store does not
/// ask for HTTPS (`OFF`, no listener yet, or a store server older than the route). Blocking.
///
/// # Errors
///
/// [`RootError`] when the store server's root is not a certificate or does not hash to what it
/// claimed: the caller refuses, and trusts nothing.
pub(crate) fn trust_step_for(
    origin: &EdgeOrigin,
    token: &str,
    saved: bool,
) -> Result<Option<PendingTrust>, RootError> {
    // Loopback is the store PC's own edge: nothing crosses the LAN, and the store server's
    // certificate names its LAN addresses, not 127.0.0.1.
    if origin.is_secure() || origin.is_loopback() {
        return Ok(None);
    }
    let trust: StoreTrust = EdgeClient::new().store_trust(origin);
    let Some(port) = trust.https_port.filter(|_| trust.wants_https()) else {
        return Ok(None);
    };
    let root = PinnedRoot::from_trust(&trust)?;
    let https_origin = store_root::https_origin(origin, port);
    // Already trusted and pinned, and the store still takes HTTP: a Linux machine whose webview
    // waits for the system store (`settle_trust`). Not asked again at every start.
    if !trust.required() && pinned_root(&https_origin).as_ref() == Some(&root) {
        return Ok(None);
    }
    Ok(Some(PendingTrust {
        http_origin: origin.clone(),
        https_origin,
        token: token.to_owned(),
        saved,
        root,
        required: trust.required(),
    }))
}

/// The root pinned for `origin` in the credential store, when it is an HTTPS origin and one is.
pub(crate) fn pinned_root(origin: &EdgeOrigin) -> Option<PinnedRoot> {
    if !origin.is_secure() {
        return None;
    }
    match vault::load_root(&origin.to_string()) {
        Ok(Some(pem)) => PinnedRoot::from_pem(&pem)
            .inspect_err(|error| {
                log::error!("the pinned root for {origin} is unreadable: {error:?}");
            })
            .ok(),
        Ok(None) => None,
        Err(error) => {
            log::error!("{error}");
            None
        }
    }
}

/// `settle_trust` found no step waiting.
pub(crate) const NO_TRUST_STEP: &str = "error.unexpected";
/// "Not now" on a store that accepts nothing but HTTPS.
pub(crate) const TRUST_REQUIRED: &str = "connect.trust.required";
/// The user store refused the root, or the person said no to Windows' confirmation.
pub(crate) const TRUST_REFUSED: &str = "connect.error.trust_refused";
