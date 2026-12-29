// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A scheduled publish of a node no store applies
//! ([ADR-0366](../../../../docs/adr/0366-campaigns-are-not-offered-until-a-till-applies-them.md)).

use pos_cloud_config::node_register::is_withdrawn;

use super::{ScheduledPublish, ScheduledPublishStore};

/// `due` without the publishes of a withdrawn node, each of which is ended here.
pub(super) async fn set_aside<S: ScheduledPublishStore>(
    scheduled: &S,
    due: Vec<ScheduledPublish>,
) -> Vec<ScheduledPublish> {
    let (withdrawn, due): (Vec<_>, Vec<_>) = due
        .into_iter()
        .partition(|publish| is_withdrawn(&publish.node_key));
    for publish in &withdrawn {
        refuse_for_good(scheduled, publish).await;
    }
    due
}

/// Ends a pending publish of a node no store applies (ADR-0366): its reason is recorded, and it is
/// cancelled so no later pass tries it.
async fn refuse_for_good<S: ScheduledPublishStore>(scheduled: &S, publish: &ScheduledPublish) {
    let reason = format!("the stores do not apply `{}` yet", publish.node_key);
    tracing::warn!(id = %publish.id, node = %publish.node_key, "a scheduled publish was refused: {reason}");
    let recorded = scheduled.mark_failed(&publish.id, &reason).await;
    let ended = scheduled.cancel(publish.tenant_id, &publish.id).await;
    if let Err(error) = recorded.and(ended.map(|_| ())) {
        tracing::error!(%error, id = %publish.id, "a refused publish could not be ended; the next pass tries");
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        FakeConfigTrees, FakeReleases, FakeScheduled, new_publish, store, tenant,
    };
    use super::super::{ScheduledPublishStore as _, pass};
    use crate::config_tree::ConfigTreeStore as _;

    #[tokio::test]
    async fn a_scheduled_publish_of_campaigns_is_refused_once_and_not_tried_again() {
        let scheduled = FakeScheduled::default();
        let config_trees = FakeConfigTrees::default();
        let mut publish = new_publish("due-1", 1_000);
        publish.node_key = "campaigns".to_owned();
        scheduled.schedule(&publish).await.expect("schedule");

        let applied = pass(&scheduled, &config_trees, &FakeReleases::default(), 5_000)
            .await
            .expect("pass");
        assert_eq!(applied, 0);
        let tree = config_trees.load(tenant(), store()).await.expect("load");
        assert!(tree.is_none(), "nothing reached the store");
        assert!(
            scheduled
                .due(tenant(), store(), 5_000)
                .await
                .expect("due")
                .is_empty()
        );
        let rows = scheduled
            .list_for_store(tenant(), store())
            .await
            .expect("list");
        assert!(rows.is_empty(), "it is no longer pending");
    }
}
