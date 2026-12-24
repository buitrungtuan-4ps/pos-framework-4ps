// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Keeping the store server's intermediate current over `/sync`
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 2).
//!
//! At start and then every [`RENEW_CHECK_EVERY`], the store server asks POS Cloud for a new
//! intermediate when it has none or 60 days remain. That covers a box activated before HTTPS
//! existed, a box claimed rather than activated, and the yearly renewal, with one rule. A refusal
//! is logged and tried again next time; the store keeps serving whatever it served.

use core::future::Future;
use core::time::Duration;
use std::path::PathBuf;

use pos_ports::cloud_sync::CloudSync;
use pos_proto::ClockSource;
use pos_proto::ids::StoreId;

use super::{StoreLanKey, load_chain, needs_renewal, save_chain};

/// How often the store server checks whether its intermediate needs renewing.
pub const RENEW_CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// What one check did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renewal {
    /// The intermediate has more than 60 days left; nothing was asked.
    Current,
    /// A new intermediate was issued and written.
    Renewed,
    /// POS Cloud issued none, or it could not be written; asked again next time.
    Failed,
}

/// Checks once, and renews when needed.
pub async fn renew_once<C: CloudSync, K: ClockSource>(
    cloud: &C,
    clock: &K,
    store: StoreId,
    key: &StoreLanKey,
    path: &std::path::Path,
) -> Renewal {
    let now_ms = clock.now().as_milliseconds_since_epoch();
    if !needs_renewal(load_chain(path, key).as_ref(), now_ms) {
        return Renewal::Current;
    }
    match cloud
        .renew_store_lan_intermediate(store, &key.public_key_base64())
        .await
    {
        Ok(grant) => match save_chain(path, key, &grant) {
            Ok(()) => {
                tracing::info!(
                    root_fingerprint = %grant.root_fingerprint,
                    intermediate_expiry_time = grant.intermediate_expiry_time,
                    "renewed this store server's store-LAN intermediate (ADR-0281)"
                );
                Renewal::Renewed
            }
            Err(error) => {
                tracing::warn!(%error, "the store-LAN intermediate could not be written");
                Renewal::Failed
            }
        },
        Err(error) => {
            tracing::info!(
                %error,
                "no store-LAN intermediate yet; the store serves HTTP and asks again later"
            );
            Renewal::Failed
        }
    }
}

/// The renewal loop: a check now, then every [`RENEW_CHECK_EVERY`], until `shutdown` resolves.
pub async fn run<C, K>(
    cloud: C,
    clock: K,
    store: StoreId,
    key: StoreLanKey,
    path: PathBuf,
    shutdown: impl Future<Output = ()> + Send,
) where
    C: CloudSync,
    K: ClockSource,
{
    let checks = async {
        let mut ticks = tokio::time::interval(RENEW_CHECK_EVERY);
        loop {
            ticks.tick().await;
            renew_once(&cloud, &clock, store, &key, &path).await;
        }
    };
    tokio::select! {
        () = checks => {}
        () = shutdown => {}
    }
}
