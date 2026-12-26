// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory draft store holds the `ConfigDrafts` contract (ADR-0331).

mod draft_contract;

use pos_cloud_config::config_drafts::InMemoryConfigDrafts;

#[tokio::test]
async fn the_in_memory_store_holds_the_draft_contract() {
    draft_contract::holds(&InMemoryConfigDrafts::new(), 0).await;
}
