// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The lease rules against an in-memory "server": two nodes never run one job at once, a node
//! whose session is ended or goes silent hands its jobs over, and shutdown frees every lease.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pos_ports::PortName;

use super::*;

const TIMINGS: LeaseTimings = LeaseTimings {
    heartbeat: Duration::from_millis(20),
    lease: Duration::from_millis(60),
};

/// The database: who holds which key, and which sessions it has ended or no longer hears.
#[derive(Default)]
struct Server {
    state: Mutex<ServerState>,
}

#[derive(Default)]
struct ServerState {
    next_session: u64,
    holders: BTreeMap<String, u64>,
    ended: BTreeSet<u64>,
    silent: BTreeSet<u64>,
    refuse_opens: bool,
}

impl Server {
    fn with<T>(&self, change: impl FnOnce(&mut ServerState) -> T) -> T {
        let mut state = self.state.lock().expect("not poisoned");
        change(&mut state)
    }

    /// Ends a session as `pg_terminate_backend` would: its keys are free at once.
    fn end(&self, session: u64) {
        self.with(|state| {
            state.ended.insert(session);
            state.holders.retain(|_, holder| *holder != session);
        });
    }

    /// Stops hearing a session, as a network partition would; its keys stay held.
    fn silence(&self, session: u64) {
        self.with(|state| {
            state.silent.insert(session);
        });
    }

    /// Ends a silent session as `idle_session_timeout` would.
    fn time_out(&self, session: u64) {
        self.end(session);
    }

    fn held(&self) -> usize {
        self.with(|state| state.holders.len())
    }
}

fn gone() -> PortError {
    PortError::unavailable(PortName::EventStore, "the session is gone")
}

/// One node's view of the server.
struct Node {
    server: Arc<Server>,
    last_session: Arc<Mutex<Option<u64>>>,
}

impl Node {
    fn new(server: &Arc<Server>) -> (Self, Arc<Mutex<Option<u64>>>) {
        let last_session = Arc::new(Mutex::new(None));
        (
            Self {
                server: Arc::clone(server),
                last_session: Arc::clone(&last_session),
            },
            last_session,
        )
    }
}

struct Session {
    server: Arc<Server>,
    id: u64,
}

impl Drop for Session {
    fn drop(&mut self) {
        // The socket closes and the server frees the session's keys, unless it no longer hears the
        // session at all: then they stay held until it times the session out.
        let heard = self.server.with(|state| !state.silent.contains(&self.id));
        if heard {
            self.server.end(self.id);
        }
    }
}

impl LeaseSource for Node {
    type Session = Session;

    async fn open(&self) -> Result<Session, PortError> {
        let id = self.server.with(|state| {
            if state.refuse_opens {
                return None;
            }
            state.next_session += 1;
            Some(state.next_session)
        });
        let id = id.ok_or_else(gone)?;
        *self.last_session.lock().expect("not poisoned") = Some(id);
        Ok(Session {
            server: Arc::clone(&self.server),
            id,
        })
    }
}

impl Session {
    async fn reach(&self) -> Result<(), PortError> {
        let (ended, silent) = self.server.with(|state| {
            (
                state.ended.contains(&self.id),
                state.silent.contains(&self.id),
            )
        });
        if silent {
            tokio::time::sleep(Duration::from_secs(3_600)).await;
        }
        if ended { Err(gone()) } else { Ok(()) }
    }
}

impl LeaseSession for Session {
    async fn try_acquire(&self, key: &str) -> Result<bool, PortError> {
        self.reach().await?;
        Ok(self.server.with(|state| {
            let holder = state.holders.entry(key.to_owned()).or_insert(self.id);
            *holder == self.id
        }))
    }

    async fn release(&self, key: &str) -> Result<(), PortError> {
        self.reach().await?;
        self.server.with(|state| {
            if state.holders.get(key) == Some(&self.id) {
                state.holders.remove(key);
            }
        });
        Ok(())
    }

    async fn heartbeat(&self) -> Result<(), PortError> {
        self.reach().await
    }
}

/// How many copies of a job are running, the most ever at once, and how many times it started.
#[derive(Default)]
struct Probe {
    active: AtomicUsize,
    most: AtomicUsize,
    starts: AtomicUsize,
}

struct Running(Arc<Probe>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Probe {
    fn enter(self: &Arc<Self>) -> Running {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        self.starts.fetch_add(1, Ordering::SeqCst);
        Running(Arc::clone(self))
    }

    fn read(&self) -> (usize, usize, usize) {
        (
            self.active.load(Ordering::SeqCst),
            self.most.load(Ordering::SeqCst),
            self.starts.load(Ordering::SeqCst),
        )
    }
}

/// A job that runs until it is stopped.
fn forever(name: &'static str, probe: &Arc<Probe>) -> LeasedJob {
    let probe = Arc::clone(probe);
    LeasedJob::new(name, move || {
        let probe = Arc::clone(&probe);
        Box::pin(async move {
            let _running = probe.enter();
            core::future::pending::<()>().await;
        })
    })
}

fn spawn_node(
    server: &Arc<Server>,
    jobs: Vec<LeasedJob>,
) -> (AbortOnDrop, Arc<Mutex<Option<u64>>>) {
    let (node, last_session) = Node::new(server);
    let task = AbortOnDrop::spawn(Box::pin(run(
        node,
        TIMINGS,
        jobs,
        core::future::pending::<()>(),
    )));
    (task, last_session)
}

fn session_of(last: &Arc<Mutex<Option<u64>>>) -> u64 {
    last.lock()
        .expect("not poisoned")
        .expect("the node opened a session")
}

async fn wait(millis: u64) {
    tokio::time::sleep(Duration::from_millis(millis)).await;
}

#[tokio::test]
async fn one_node_runs_each_job_and_a_second_node_runs_none() {
    let server = Arc::new(Server::default());
    let (projector, webhooks) = (Arc::new(Probe::default()), Arc::new(Probe::default()));
    let (_a, _) = spawn_node(
        &server,
        vec![
            forever("projector", &projector),
            forever("webhooks", &webhooks),
        ],
    );
    wait(200).await;
    let (_b, _) = spawn_node(
        &server,
        vec![
            forever("projector", &projector),
            forever("webhooks", &webhooks),
        ],
    );
    wait(300).await;

    assert_eq!(projector.read(), (1, 1, 1));
    assert_eq!(webhooks.read(), (1, 1, 1));
}

#[tokio::test]
async fn a_job_starts_only_after_one_lease_has_passed() {
    let server = Arc::new(Server::default());
    let probe = Arc::new(Probe::default());
    let (_a, _) = spawn_node(&server, vec![forever("projector", &probe)]);

    wait(40).await;
    assert_eq!(probe.read().2, 0, "won, but waiting out a lease");
    wait(200).await;
    assert_eq!(probe.read(), (1, 1, 1));
}

#[tokio::test]
async fn an_ended_session_hands_the_job_over_without_two_running() {
    let server = Arc::new(Server::default());
    let probe = Arc::new(Probe::default());
    let (_a, a_session) = spawn_node(&server, vec![forever("projector", &probe)]);
    wait(200).await;
    let (_b, _) = spawn_node(&server, vec![forever("projector", &probe)]);
    wait(100).await;

    server.end(session_of(&a_session));
    wait(400).await;

    let (active, most, starts) = probe.read();
    assert_eq!((active, most), (1, 1), "never two at once");
    assert!(starts >= 2, "someone took over; started {starts} times");
}

#[tokio::test]
async fn a_silent_node_stops_before_the_server_frees_its_lease() {
    let server = Arc::new(Server::default());
    let probe = Arc::new(Probe::default());
    let (_a, a_session) = spawn_node(&server, vec![forever("projector", &probe)]);
    wait(200).await;
    let (_b, _) = spawn_node(&server, vec![forever("projector", &probe)]);
    wait(100).await;

    let a = session_of(&a_session);
    server.silence(a);
    // The node stops within one lease and a heartbeat; nobody runs the job meanwhile.
    wait(250).await;
    assert_eq!(
        probe.read().0,
        0,
        "the silent node stopped and nobody took over yet"
    );
    // The server ends the quiet session at twice the lease, and only then can another node win.
    server.time_out(a);
    wait(300).await;

    let (active, most, starts) = probe.read();
    assert_eq!((active, most, starts), (1, 1, 2));
}

#[tokio::test]
async fn a_job_that_ends_on_its_own_gives_its_lease_back_and_runs_again() {
    let server = Arc::new(Server::default());
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&starts);
    let job = LeasedJob::new("einvoice", move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    });
    let (_a, _) = spawn_node(&server, vec![job]);

    wait(500).await;

    assert!(starts.load(Ordering::SeqCst) >= 2, "it was started again");
}

#[tokio::test]
async fn shutdown_stops_every_job_and_frees_every_lease() {
    let server = Arc::new(Server::default());
    let probe = Arc::new(Probe::default());
    let (node, _) = Node::new(&server);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(run(
        node,
        TIMINGS,
        vec![forever("projector", &probe), forever("alerts", &probe)],
        async {
            let _ = stopped.await;
        },
    ));
    wait(200).await;
    assert_eq!(probe.read().0, 2);
    assert_eq!(server.held(), 2);

    let _ = stop.send(());
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the supervisor ends on shutdown")
        .expect("it does not panic");

    assert_eq!(probe.read().0, 0);
    assert_eq!(server.held(), 0);
}

#[tokio::test]
async fn a_session_that_cannot_open_is_tried_again() {
    let server = Arc::new(Server::default());
    server.with(|state| state.refuse_opens = true);
    let probe = Arc::new(Probe::default());
    let (_a, _) = spawn_node(&server, vec![forever("projector", &probe)]);
    wait(100).await;
    assert_eq!(probe.read().2, 0);

    server.with(|state| state.refuse_opens = false);
    wait(300).await;
    assert_eq!(probe.read(), (1, 1, 1));
}

#[tokio::test]
async fn an_aborted_supervisor_takes_its_jobs_down() {
    let server = Arc::new(Server::default());
    let probe = Arc::new(Probe::default());
    let (a, _) = spawn_node(&server, vec![forever("projector", &probe)]);
    wait(200).await;
    assert_eq!(probe.read().0, 1);

    a.stop().await;
    wait(50).await;

    assert_eq!(probe.read().0, 0);
    assert_eq!(server.held(), 0);
}
