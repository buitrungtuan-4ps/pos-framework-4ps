// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What nearly every test starts from: the fixed clock, the made-up tenant, store and secrets, and
//! the application over in-memory stores.

use pos_cloud::Cloud;
use pos_cloud::http::CloudApp;
use pos_contract_tests::fixtures;
use pos_fakes::{FakeClock, FakeStore};
use pos_proto::BusinessDate;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

use crate::{FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, internal_secret};

/// A fixed 16-byte salt, so a hashed fixture is deterministic. Never used in production.
pub(crate) const SALT: &[u8] = b"a-fixed-test-slt";

/// The instant `clock()` is fixed at, in milliseconds and in seconds — the second form is what the
/// TOTP code the admin tests submit is computed for.
pub(crate) const NOW_MS: i64 = 1_700_000_000_000;

pub(crate) const NOW_UNIX_SECS: u64 = 1_700_000_000;

/// The obviously-fake super-admin secrets the admin tests use; never real credentials.
pub(crate) const ADMIN_PASSWORD: &str = "a-strong-admin-passphrase";

pub(crate) const ADMIN_TOTP_SEED: &[u8] = b"12345678901234567890123456789012";

pub(crate) fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(0x0ADA))
}

pub(crate) fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(0x7E11A))
}

/// A low-entropy, obviously-fake secret so no real key material is committed.
pub(crate) const FAKE_SECRET: &str = "fakesecretfortestsonly";

/// A clock fixed well past the epoch, so an issued key (with no expiry) is live.
pub(crate) fn clock() -> FakeClock {
    FakeClock::new(Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"))
}

/// A run of activation events, re-dated onto `business_date` (`YYYY-MM-DD`).
pub(crate) fn dated(
    first_seed: u32,
    count: u32,
    year: i16,
    month: u8,
    day: u8,
) -> Vec<EventEnvelope<RawPayload>> {
    let date = BusinessDate::from_ymd(year, month, day).expect("a valid date");
    let mut events = fixtures::activations(store_id(), first_seed, count);
    for event in &mut events {
        event.business_date = date;
    }
    events
}

/// The full application state type over the fakes.
pub(crate) type FakeApp =
    CloudApp<FakeStore, FakeRollups, FakeKeys, FakeClock, FakeAdmin, FakeConfigTrees, FakeWebhooks>;

/// Builds an application state over the fakes, with an unprovisioned admin (the `/admin` routes are
/// reachable but no login can succeed) — enough for the ingest and `/v1` tests.
pub(crate) fn app(cloud: Cloud<FakeStore>, rollups: FakeRollups, keys: FakeKeys) -> FakeApp {
    app_with_admin(cloud, rollups, keys, FakeAdmin::default())
}

/// Builds an application state over the fakes with a specific admin store, for the `/admin` tests.
pub(crate) fn app_with_admin(
    cloud: Cloud<FakeStore>,
    rollups: FakeRollups,
    keys: FakeKeys,
    admin: FakeAdmin,
) -> FakeApp {
    app_full(cloud, rollups, keys, admin, FakeConfigTrees::default())
}

/// Builds an application state over the fakes with specific admin and config-tree stores, for the
/// config-authoring tests that inspect the persisted tree.
pub(crate) fn app_full(
    cloud: Cloud<FakeStore>,
    rollups: FakeRollups,
    keys: FakeKeys,
    admin: FakeAdmin,
    config_trees: FakeConfigTrees,
) -> FakeApp {
    app_all(
        cloud,
        rollups,
        keys,
        admin,
        config_trees,
        FakeWebhooks::default(),
    )
}

/// Builds an application state over the fakes with a specific webhook store too, for the webhook
/// admin-route tests that inspect what was registered.
pub(crate) fn app_all(
    cloud: Cloud<FakeStore>,
    rollups: FakeRollups,
    keys: FakeKeys,
    admin: FakeAdmin,
    config_trees: FakeConfigTrees,
    webhooks: FakeWebhooks,
) -> FakeApp {
    // Every test app carries the `/internal` secret, because `CloudConfig::validate` means a booted
    // process always does (ADR-0097). The refusal path is exercised deliberately, not by default.
    CloudApp::new(cloud, rollups, keys, clock(), admin, config_trees, webhooks)
        .with_internal_shared_secret(Some(internal_secret()))
}
