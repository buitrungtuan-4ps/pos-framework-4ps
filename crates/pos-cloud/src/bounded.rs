// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Running many jobs a few at a time on one task: the rollup projector's stores, and the webhook
//! dispatcher's hosts.

use core::future::{Future, poll_fn};
use core::num::NonZeroUsize;
use core::pin::Pin;
use core::task::Poll;

/// Runs `jobs` with at most `limit` of them in flight at once, on the calling task, handing each
/// output to `done` as it finishes.
pub(crate) async fn bounded<F: Future>(
    jobs: impl IntoIterator<Item = F>,
    limit: NonZeroUsize,
    mut done: impl FnMut(F::Output),
) {
    let mut waiting = jobs.into_iter();
    let mut running: Vec<Pin<Box<F>>> = Vec::with_capacity(limit.get());
    loop {
        while running.len() < limit.get() {
            let Some(job) = waiting.next() else { break };
            running.push(Box::pin(job));
        }
        if running.is_empty() {
            return;
        }
        let (at, output) = poll_fn(|context| {
            for (at, job) in running.iter_mut().enumerate() {
                if let Poll::Ready(output) = job.as_mut().poll(context) {
                    return Poll::Ready((at, output));
                }
            }
            Poll::Pending
        })
        .await;
        drop(running.swap_remove(at));
        done(output);
    }
}
