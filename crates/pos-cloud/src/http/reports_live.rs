// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Tells an open console which stores' reports changed
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 2): `GET /admin/reports/live`, server-sent events that carry store ids and no figure. The screen
//! reads its figures again through the route it has, so what a person may read is decided there.
//!
//! One task a node reads every store's cursor four times a second while anybody listens, compares it with
//! the read before and tells each listener of its own tenant's stores. A node that did not count the events
//! itself tells its listeners just as soon. A listener that is slow to read is told once that something
//! changed, never of a queue.

use core::time::Duration;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bytes::Bytes;
use pos_cloud_api::auth::admin::{AdminStore, current_session_token_hash};
use pos_cloud_api::auth::console_rbac::ConsolePermission;
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::{api_error, parse_ulid_fields};
use pos_ports::PortError;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::qr_http::status::EventBody;

/// How often the cursors are read while anybody listens.
const EVERY: Duration = Duration::from_millis(250);
/// How long a stream lives: signing in and permissions are asked again by the next one.
const LIFE: Duration = Duration::from_secs(5 * 60);
/// How often a quiet stream says that it is still there, for the proxies on its way.
const STILL_HERE: Duration = Duration::from_secs(15);
/// The most streams a node holds.
const STREAMS_MAX: usize = 2_000;
/// The most streams of one session.
const SESSION_STREAMS_MAX: usize = 5;
/// The most stores one event names. More, and it says only that stores changed.
const NAMED_MAX: usize = 50;
/// How many events wait for a listener that is slow to read.
const BUFFER: usize = 4;

/// How far each store's reports have been counted, and up to when it has reported: a change of either is one
/// of what the screen shows.
pub type Cursors = HashMap<(TenantId, StoreId), (u64, Option<i64>)>;

/// Where the cursors are read: `store-postgres`, or a fake.
pub trait CountedUpTo: Clone + Send + Sync + 'static {
    /// Every store's.
    fn cursors(&self) -> impl Future<Output = Result<Cursors, PortError>> + Send;
}

impl CountedUpTo for store_postgres::PostgresRollups {
    async fn cursors(&self) -> Result<Cursors, PortError> {
        Ok(self.head_positions().await?.into_iter().collect())
    }
}

/// One open stream.
#[derive(Debug)]
struct Listener {
    tenant: TenantId,
    /// The one store it asked about, or every store of its tenant.
    store: Option<StoreId>,
    session: [u8; 32],
    sender: mpsc::Sender<Bytes>,
    ends: Instant,
    last_said: Instant,
    /// It is to read everything again: it is new, or something changed while its buffer was full.
    owed: bool,
}

#[derive(Debug, Default)]
struct Listeners {
    open: Vec<Listener>,
    /// Whether the task that reads the cursors runs.
    reading: bool,
}

/// The open streams of this node, over where the cursors are read.
#[derive(Debug, Clone)]
pub struct ReportsLive<U> {
    counted: U,
    listeners: Arc<Mutex<Listeners>>,
}

/// Why a stream was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// This session holds five already.
    Session,
    /// This node holds as many as it can.
    Node,
}

impl<U: CountedUpTo> ReportsLive<U> {
    /// No stream yet.
    #[must_use]
    pub fn new(counted: U) -> Self {
        Self {
            counted,
            listeners: Arc::default(),
        }
    }

    fn listeners(&self) -> std::sync::MutexGuard<'_, Listeners> {
        self.listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a stream for `session`, and starts the reading if nobody listened.
    fn listen(
        &self,
        (tenant, store): (TenantId, Option<StoreId>),
        session: [u8; 32],
    ) -> Result<mpsc::Receiver<Bytes>, Refused> {
        let (sender, receiver) = mpsc::channel(BUFFER);
        let now = Instant::now();
        let mut listeners = self.listeners();
        listeners.open.retain(|open| !open.sender.is_closed());
        if listeners.open.len() >= STREAMS_MAX {
            return Err(Refused::Node);
        }
        let own = listeners.open.iter().filter(|open| open.session == session);
        if own.count() >= SESSION_STREAMS_MAX {
            return Err(Refused::Session);
        }
        // The browser comes back at its own moment, between one and four seconds, not all of them together.
        let wait = 1_000 + (listeners.open.len() * 370) % 3_000;
        let hello = format!("retry: {wait}\n\n");
        // The channel is new and holds more than one, so this cannot fail.
        let _ = sender.try_send(Bytes::from(hello));
        listeners.open.push(Listener {
            tenant,
            store,
            session,
            sender,
            ends: now + LIFE,
            last_said: now,
            // Its first event, once the cursors were read: what changed while it was away is behind that.
            owed: true,
        });
        if !listeners.reading {
            listeners.reading = true;
            let live = self.clone();
            tokio::spawn(async move { live.read_while_heard().await });
        }
        Ok(receiver)
    }

    /// Reads the cursors and tells who listens, until nobody does.
    async fn read_while_heard(self) {
        let mut before: Option<Cursors> = None;
        loop {
            match self.counted.cursors().await {
                Ok(now) => {
                    let changed = before.as_ref().map(|before| changed(before, &now));
                    before = Some(now);
                    if !self.tell(&changed.unwrap_or_default(), Instant::now()) {
                        return;
                    }
                }
                // The next read compares with the last good one, so nothing that changed is lost.
                Err(error) => {
                    tracing::warn!(%error, "reading how far the reports have counted failed");
                    if !self.tell(&[], Instant::now()) {
                        return;
                    }
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    /// Tells each listener of the stores among `changed` it asked about, and lets go of those that left or
    /// whose time is over. Whether anybody still listens.
    fn tell(&self, changed: &[Change], now: Instant) -> bool {
        let mut listeners = self.listeners();
        listeners.open.retain_mut(|open| {
            if now >= open.ends || open.sender.is_closed() {
                return false;
            }
            let own = |counted: bool| -> Vec<StoreId> {
                let own = changed.iter().filter(|change| {
                    change.counted == counted
                        && change.tenant == open.tenant
                        && open.store.is_none_or(|asked| asked == change.store)
                });
                own.map(|change| change.store).collect()
            };
            let (counted, reported) = (own(true), own(false));
            let quiet = counted.is_empty() && reported.is_empty();
            let said = if open.owed {
                event(CHANGED, &[])
            } else if !quiet {
                let mut said = Vec::new();
                if !counted.is_empty() {
                    said.extend(event(CHANGED, &counted));
                }
                if !reported.is_empty() {
                    said.extend(event(REPORTED, &reported));
                }
                Bytes::from(said)
            } else if now.duration_since(open.last_said) >= STILL_HERE {
                Bytes::from_static(b": still here\n\n")
            } else {
                return true;
            };
            if open.sender.try_send(said).is_ok() {
                open.last_said = now;
                open.owed = false;
            } else {
                open.owed = open.owed || !quiet;
            }
            true
        });
        listeners.reading = !listeners.open.is_empty();
        listeners.reading
    }
}

/// One store of which something changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Change {
    tenant: TenantId,
    store: StoreId,
    /// Whether its figures moved, or only the time up to which it has reported.
    counted: bool,
}

/// The stores counted further, for the first time or from the start again, and those that only reported.
fn changed(before: &Cursors, now: &Cursors) -> Vec<Change> {
    let change = |(tenant, store): &(TenantId, StoreId), counted| Change {
        tenant: *tenant,
        store: *store,
        counted,
    };
    let moved = now
        .iter()
        .filter_map(|(store, at)| match before.get(store) {
            Some(before) if before == at => None,
            Some((counted, _)) => Some(change(store, *counted != at.0)),
            None => Some(change(store, true)),
        });
    let gone = before.keys().filter(|store| !now.contains_key(*store));
    moved.chain(gone.map(|store| change(store, true))).collect()
}

/// The event that says figures moved.
const CHANGED: &str = "changed";
/// The event that says only how complete a report is moved: a store in contact says so every minute, and a
/// chain's figures are not read again for that.
const REPORTED: &str = "reported";

/// One event of `kind`. No store named means that any may have changed.
fn event(kind: &str, stores: &[StoreId]) -> Bytes {
    let named = if stores.len() > NAMED_MAX {
        &[]
    } else {
        stores
    };
    let stores: Vec<String> = named.iter().map(ToString::to_string).collect();
    let data = serde_json::json!({ "store_ids": stores });
    Bytes::from(format!("event: {kind}\ndata: {data}\n\n"))
}

/// What the route needs.
#[derive(Debug, Clone)]
struct LiveState<U, A, C> {
    live: ReportsLive<U>,
    admin: A,
    clock: C,
}

/// The route over `live`.
pub fn reports_live_router<U, A, C>(live: ReportsLive<U>, admin: A, clock: C) -> Router
where
    U: CountedUpTo,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/reports/live", get(admin_reports_live::<U, A, C>))
        .with_state(LiveState { live, admin, clock })
}

/// What the stream is asked.
#[derive(Debug, Deserialize)]
struct LiveQuery {
    tenant_id: String,
    #[serde(default)]
    store_id: Option<String>,
}

#[utoipa::path(
    get,
    path = "/admin/reports/live",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The tenant whose reports to follow (a 26-character ULID)"),
        ("store_id" = Option<String>, Query, description = "One store of it; every store when absent"),
    ),
    responses(
        (status = 200, body = String, content_type = "text/event-stream", description = "A stream of `changed` \
                                      events, the first at once, each `{\"store_ids\": [...]}` with the stores whose \
                                      figures changed, or none where more than 50 did: read the \
                                      figures again. `reported` is the same for stores of which \
                                      only the time they have reported up to moved. It ends after five minutes, and the next one \
                                      asks for the session and its role again (ADR-0385). No figure"),
        (status = 400, description = "tenant_id is absent or not a ULID, or store_id is not one", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 429, description = "The session holds five streams, or the node 2,000: read the reports \
                                      from time to time instead", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "reports",
)]
/// Follows a tenant's reports. The tenant is the one the request names, as in every report route, because a
/// console session belongs to none; the permission is the one those routes ask for.
async fn admin_reports_live<U, A, C>(
    State(state): State<LiveState<U, A, C>>,
    headers: HeaderMap,
    Query(query): Query<LiveQuery>,
) -> Response
where
    U: CountedUpTo,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::Read,
    )
    .await
    {
        return denied;
    }
    let tenant = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant]) => TenantId::new(tenant),
        Err(refusal) => return refusal,
    };
    let store = match query.store_id.as_deref().filter(|id| !id.is_empty()) {
        None => None,
        Some(id) => match parse_ulid_fields([("store_id", id)]) {
            Ok([store]) => Some(StoreId::new(store)),
            Err(refusal) => return refusal,
        },
    };
    // The permission check read the session from this same cookie.
    let session = current_session_token_hash(&headers).unwrap_or_default();
    let receiver = match state.live.listen((tenant, store), session) {
        Ok(receiver) => receiver,
        Err(refused) => {
            let why = match refused {
                Refused::Session => "this session follows five reports already",
                Refused::Node => {
                    "too many reports are followed; read them from time to time instead"
                }
            };
            return api_error(ErrorStatus::ResourceExhausted, why).into_response();
        }
    };
    let mut response = Response::new(Body::new(EventBody::new(receiver)));
    let headers = response.headers_mut();
    let stream = HeaderValue::from_static("text/event-stream");
    headers.insert(header::CONTENT_TYPE, stream);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // A proxy that buffers would hold every event back until the stream ended.
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use bytes::Bytes;
    use pos_ports::PortError;
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::ulid::Ulid;
    use tokio::sync::mpsc::Receiver;

    use super::{CountedUpTo, Cursors, LIFE, Refused, ReportsLive, SESSION_STREAMS_MAX};

    #[derive(Debug, Clone, Default)]
    struct Fake(Arc<Mutex<Cursors>>);

    impl CountedUpTo for Fake {
        async fn cursors(&self) -> Result<Cursors, PortError> {
            Ok(self.0.lock().expect("lock").clone())
        }
    }

    impl Fake {
        fn count(&self, tenant: TenantId, store: StoreId, to: u64) {
            self.0
                .lock()
                .expect("lock")
                .insert((tenant, store), (to, None));
        }
    }

    fn tenant(n: u128) -> TenantId {
        TenantId::new(Ulid::from_u128(n))
    }

    fn store(n: u128) -> StoreId {
        StoreId::new(Ulid::from_u128(n))
    }

    /// The stores each `changed` event waiting in `stream` names.
    fn heard(stream: &mut Receiver<Bytes>) -> Vec<Vec<String>> {
        let mut events = Vec::new();
        while let Ok(event) = stream.try_recv() {
            let text = String::from_utf8(event.to_vec()).expect("text");
            if let Some(data) = text.strip_prefix("event: changed\ndata: ") {
                let mut data: HashMap<String, Vec<String>> =
                    serde_json::from_str(data.trim()).expect("JSON");
                events.push(data.remove("store_ids").expect("ids"));
            }
        }
        events
    }

    /// Two tenants listen: neither hears of the other's stores, and one that asked about a store hears of no
    /// other.
    #[tokio::test(start_paused = true)]
    async fn a_listener_hears_only_of_the_stores_it_may_read() {
        let counted = Fake::default();
        counted.count(tenant(1), store(1), 1);
        let live = ReportsLive::new(counted.clone());
        let mut chain = live.listen((tenant(1), None), [1; 32]).expect("a stream");
        let mut one = live
            .listen((tenant(1), Some(store(1))), [1; 32])
            .expect("a stream");
        let mut other = live.listen((tenant(2), None), [2; 32]).expect("a stream");
        tokio::time::sleep(super::EVERY * 2).await;
        for stream in [&mut chain, &mut one, &mut other] {
            assert_eq!(heard(stream), [[""; 0]], "read once, whatever it missed");
        }

        counted.count(tenant(1), store(2), 5);
        counted.count(tenant(2), store(3), 6);
        tokio::time::sleep(super::EVERY * 2).await;
        assert_eq!(heard(&mut chain), [[store(2).to_string()]]);
        assert!(heard(&mut one).is_empty());
        assert_eq!(heard(&mut other), [[store(3).to_string()]]);

        counted
            .0
            .lock()
            .expect("lock")
            .remove(&(tenant(1), store(1)));
        tokio::time::sleep(super::EVERY * 2).await;
        assert_eq!(heard(&mut one), [[store(1).to_string()]], "reset");
        assert!(heard(&mut other).is_empty());
    }

    /// A heartbeat moves the time a store has reported up to, and no figure: that is another event, so that a
    /// chain's screen does not read its figures again for it.
    #[tokio::test(start_paused = true)]
    async fn a_store_that_only_reported_is_another_event() {
        let counted = Fake::default();
        counted.count(tenant(1), store(1), 1);
        let live = ReportsLive::new(counted.clone());
        let mut chain = live.listen((tenant(1), None), [1; 32]).expect("a stream");
        tokio::time::sleep(super::EVERY * 2).await;
        heard(&mut chain);
        let report = |to, until| {
            let mut cursors = counted.0.lock().expect("lock");
            cursors.insert((tenant(1), store(1)), (to, Some(until)));
        };
        report(1, 60);
        tokio::time::sleep(super::EVERY * 2).await;
        let said = chain.try_recv().expect("an event");
        assert!(said.starts_with(b"event: reported\n"), "{said:?}");
        report(2, 70);
        tokio::time::sleep(super::EVERY * 2).await;
        assert_eq!(heard(&mut chain), [[store(1).to_string()]]);
    }

    /// Many stores at once are one short event, and a listener that does not read is owed one, not a queue.
    #[tokio::test(start_paused = true)]
    async fn many_changes_are_one_event() {
        let counted = Fake::default();
        let live = ReportsLive::new(counted.clone());
        let mut chain = live.listen((tenant(1), None), [1; 32]).expect("a stream");
        tokio::time::sleep(super::EVERY * 2).await;
        heard(&mut chain);
        for at in 1..=20 {
            for n in 0..200 {
                counted.count(tenant(1), store(n), at);
            }
            tokio::time::sleep(super::EVERY).await;
        }
        let events = heard(&mut chain);
        assert!(events.len() <= super::BUFFER, "{}", events.len());
        assert!(events.iter().all(Vec::is_empty), "no store is named");
        tokio::time::sleep(super::EVERY * 2).await;
        assert_eq!(heard(&mut chain).len(), 1, "the change it was owed");
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_and_a_session_holds_five() {
        let live = ReportsLive::new(Fake::default());
        let ask = || live.listen((tenant(1), None), [1; 32]);
        let mut held: Vec<_> = (0..SESSION_STREAMS_MAX).map(|_| ask()).collect();
        assert_eq!(ask().expect_err("a sixth"), Refused::Session);
        live.listen((tenant(1), None), [2; 32])
            .expect("another session");
        drop(held.pop());
        held.push(ask());
        assert!(held.iter().all(Result::is_ok));

        tokio::time::sleep(LIFE + super::EVERY * 2).await;
        for stream in held {
            let mut stream = stream.expect("a stream");
            while stream.try_recv().is_ok() {}
            assert!(stream.recv().await.is_none(), "it ended");
        }
        assert!(
            !live.listeners().reading,
            "nobody listens, so nothing is read"
        );
    }
}
