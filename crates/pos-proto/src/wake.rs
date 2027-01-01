// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the cloud tells a store when a publish changed its configuration
//! ([ADR-0195](../../../docs/adr/0195-the-cloud-wakes-a-store-to-pull-its-config.md)), in the answer to the
//! order request the store holds open
//! ([ADR-0376](../../../docs/adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)).
//!
//! A wake only triggers the pull the store already runs; it carries no configuration. It names the
//! version the publish produced, so a store that already holds it does nothing.

use serde::{Deserialize, Serialize};

use crate::ids::ConfigVersionId;

/// A publish changed this store's configuration to `config_version_id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigWake {
    /// The version the publish produced. A store holding it already does nothing.
    pub config_version_id: ConfigVersionId,
}
