// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entry for HTTPS on the store LAN
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 5), apart from `nodes.rs`, which is at its size limit.

use crate::store_lan::{PublishedStoreLanTls, StoreLanTlsMode};
use crate::wire_enum::WireEnum;

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape, choices};

/// The `store_lan_tls` node's `mode`.
pub(super) fn store_lan_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedStoreLanTls::NODE,
        field: "mode",
        shape: SettingShape::Choice {
            values: choices::<StoreLanTlsMode>(),
            default: PublishedStoreLanTls::default().mode().as_wire(),
            // A canary ring chooses which stores move; no template turns HTTPS on.
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "Whether the store server serves the store's devices over HTTPS under the \
                  deployment's own root. `STORE_LAN_TLS_MODE_OFF`, the default, is HTTP only, as \
                  before. `_OFFERED` serves HTTPS beside HTTP: a device that trusts the root moves \
                  to it, and one that does not keeps working over HTTP. `_REQUIRED` serves \
                  everything over HTTPS; HTTP then serves only the health check, pairing, the root \
                  download, the till's own files and a redirect, so a device that does not trust \
                  the root yet is shown the trust step. Rolled out by canary (ADR-0281).",
    }]
}
