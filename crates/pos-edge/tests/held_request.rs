// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `StoreWake` contract suite over the order request a store holds open
//! ([ADR-0376](../../../docs/adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)),
//! with the cloud's side being what each answer names.

use core::time::Duration;
use std::sync::Mutex;

use pos_contract_tests::harness::{Setup, StoreWakeHarness};
use pos_edge::held_request::HeldRequest;
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use pos_proto::wake::ConfigWake;

/// The held requests of the case's stores, so a wake sent to one is an answer to its own.
#[derive(Default)]
struct HeldHarness(Mutex<Vec<(StoreId, HeldRequest)>>);

impl StoreWakeHarness for HeldHarness {
    type Wake = HeldRequest;

    fn store_ids(&self) -> (StoreId, StoreId) {
        (
            StoreId::new(Ulid::from_u128(1)),
            StoreId::new(Ulid::from_u128(2)),
        )
    }

    async fn subscribe(&self, store_id: StoreId) -> Setup<HeldRequest> {
        let held = HeldRequest::new(None);
        held.answered(Some(""));
        self.0
            .lock()
            .expect("not poisoned")
            .push((store_id, held.clone()));
        Ok(held)
    }

    async fn send(&self, store_id: StoreId, wake: &ConfigWake) -> Setup<()> {
        for (store, held) in self.0.lock().expect("not poisoned").iter() {
            if *store == store_id {
                held.answered(Some(&wake.config_version_id.to_string()));
            }
        }
        Ok(())
    }

    async fn reconnect(&self, wake: &HeldRequest) -> Setup<()> {
        wake.lost();
        wake.answered(Some(""));
        Ok(())
    }

    fn patience(&self) -> Duration {
        Duration::from_millis(50)
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime")
        .block_on(future)
}

mod contract {
    use super::{HeldHarness, block_on};

    pos_contract_tests::store_wake_suite!(HeldHarness::default(), block_on);
}
