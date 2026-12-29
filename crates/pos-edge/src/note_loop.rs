// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store drops a guest note once nothing can show it again, on its own clock
//! ([ADR-0364](../../../docs/adr/0364-a-bumped-ticket-comes-back-for-a-minute.md) decision 8).
//!
//! A paid order's note is held past its bump for as long as the bump can be recalled. The acts that
//! end a note drop it as they happen, and nothing happens when that time runs out, so this looks
//! each second. It costs nothing while no note is held.

use std::sync::Arc;
use std::time::Duration;

use crate::app::Edge;
use pos_edge_app::store::EdgeStore;

/// How often the store looks for a note nothing can show again.
const TICK: Duration = Duration::from_secs(1);

/// Spawns the loop until `shutdown_rx` says stop.
pub fn spawn_note_drops<S>(edge: &Arc<Edge<S>>, shutdown_rx: &tokio::sync::watch::Receiver<bool>)
where
    S: EdgeStore + Send + Sync + 'static,
{
    let edge = Arc::clone(edge);
    let mut shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(TICK);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _instant = ticks.tick() => edge.forget_notes_off_screen(),
            }
        }
    });
}
