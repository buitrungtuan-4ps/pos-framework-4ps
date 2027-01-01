// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store compares its log with the cloud's by business day, and sends again what the cloud lost
//! ([ADR-0381](../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)).
//!
//! The edge and its SQLite log are the real ones. The cloud is a stand-in that answers its three routes from
//! the events it was given; that the real one answers so is `pos-cloud`'s own test. The store's clock is the
//! real one too, so "tomorrow" is a `now` passed to the comparison.

use core::num::NonZeroU32;
use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cloud_sync_http::{HttpLink, HttpResponse, HttpTransport, TransportError};
use pos_core::decision::Actor;
use pos_edge::event_publish::EventPublisher;
use pos_edge::heartbeat_client::HeartbeatSource as _;
use pos_edge::log_compare::{Compared, LogCompare};
use pos_edge::{Edge, EdgeSession, InMemoryReceipts, StoreIdentity, SystemClock};
use pos_ports::event_store::{EventStore as _, OutboxPosition};
use pos_proto::ClockSource as _;
use pos_proto::ReleaseTag;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{DeviceId, EmployeeId, EventId, StoreId, TableId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use store_sqlite::SqliteStore;
use tokio::time::Instant;

const DAY_MS: i64 = 86_400_000;

type Events = BTreeMap<EventId, EventEnvelope<RawPayload>>;

/// What the event route is sent.
#[derive(serde::Deserialize)]
struct Batch {
    events: Vec<EventEnvelope<RawPayload>>,
}

/// A cloud that holds the events it was given, and remembers what it was asked.
#[derive(Clone, Default)]
struct Cloud {
    events: Arc<Mutex<Events>>,
    asked: Arc<Mutex<Vec<(String, Value)>>>,
    /// Whether it is out of reach once a store has sent events again.
    gone_after_events: Arc<Mutex<bool>>,
}

impl Cloud {
    /// The answer to `body`, whose events are read from its own text: a payload is hashed as it is written.
    fn answer(&self, route: &str, body: &Value, text: &[u8]) -> Value {
        let mut events = self.events.lock().expect("lock");
        match route {
            "reconcile/days" => {
                let differs = |day: &&Value| {
                    let of_day = |event: &&EventEnvelope<RawPayload>| {
                        day["business_date"] == event.business_date.to_string()
                    };
                    let last: EventId =
                        serde_json::from_value(day["last_event_id"].clone()).expect("an event id");
                    let held = events.values().filter(of_day).count();
                    day["events"] != held || !events.contains_key(&last)
                };
                let days = body["days"].as_array().expect("days");
                let differing: Vec<_> = days.iter().filter(differs).collect();
                let dates: Vec<_> = differing.iter().map(|day| &day["business_date"]).collect();
                json!({ "differing": dates })
            }
            "reconcile" => {
                let ids: Vec<EventId> =
                    serde_json::from_value(body["event_ids"].clone()).expect("ids");
                let missing: Vec<_> = ids.iter().filter(|id| !events.contains_key(id)).collect();
                json!({ "missing": missing })
            }
            "events/hello" => json!({ "outcome": "accepted", "protocol_version": 1 }),
            "events" => {
                let batch: Batch = serde_json::from_slice(text).expect("events");
                let batch = batch.events;
                let accepted = batch.len();
                events.extend(batch.into_iter().map(|event| (event.event_id, event)));
                json!({ "accepted": accepted })
            }
            other => panic!("the store asked {other}"),
        }
    }

    fn routes(&self) -> Vec<String> {
        let asked = std::mem::take(&mut *self.asked.lock().expect("lock"));
        asked.into_iter().map(|(route, _)| route).collect()
    }

    fn lose(&self, id: EventId) {
        self.events.lock().expect("lock").remove(&id);
    }
}

impl HttpTransport for Cloud {
    async fn post_json(&self, path: &str, body: Vec<u8>) -> Result<HttpResponse, TransportError> {
        let own = format!("/sync/stores/{}/", store_id());
        let route = path.strip_prefix(&own).expect("the store's own routes");
        let read: Value = serde_json::from_slice(&body).expect("JSON");
        let answer = self.answer(route, &read, &body);
        let mut asked = self.asked.lock().expect("lock");
        let gone = *self.gone_after_events.lock().expect("lock");
        if gone && asked.iter().any(|(route, _)| route == "events") {
            return Err(TransportError::new("the line is down"));
        }
        asked.push((route.to_owned(), read));
        Ok(HttpResponse {
            status: 200,
            body: serde_json::to_vec(&answer).expect("encodes"),
            headers: Vec::new(),
        })
    }

    async fn post_bytes(
        &self,
        path: &str,
        _content_type: &str,
        _body: Vec<u8>,
    ) -> Result<HttpResponse, TransportError> {
        panic!("the store sent bytes to {path}")
    }
}

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(1))
}

fn actor() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn in_days(days: i64) -> Timestamp {
    let now = SystemClock.now().as_milliseconds_since_epoch();
    Timestamp::from_milliseconds_since_epoch(now + days * DAY_MS).expect("instant")
}

struct Shop {
    _dir: tempfile::TempDir,
    store: SqliteStore,
    edge: Arc<Edge<SqliteStore>>,
    cloud: Cloud,
}

impl Shop {
    /// A store that has seated four tables, none of whose events has been sent.
    async fn open() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SqliteStore::open(dir.path().join("store.db")).expect("open");
        let edge = Edge::new(
            store.clone(),
            StoreIdentity::for_store(store_id()),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        for table in 0..4 {
            edge.seat_table(actor(), TableId::new(Ulid::from_u128(40 + table)), None)
                .await
                .expect("seats");
        }
        Self {
            _dir: dir,
            store,
            edge: Arc::new(edge),
            cloud: Cloud::default(),
        }
    }

    /// The outbox reaches the cloud, and the ids that did, in the order they were committed.
    async fn send(&self) -> Vec<EventId> {
        let most = NonZeroU32::new(1_000).expect("positive");
        let batch = self
            .store
            .outbox_batch(store_id(), OutboxPosition::START, most);
        let batch = batch.await.expect("read the outbox");
        let through = batch.last().expect("something to send").position;
        self.store
            .acknowledge_outbox(store_id(), through)
            .await
            .expect("acknowledge");
        let mut events = self.cloud.events.lock().expect("lock");
        batch
            .into_iter()
            .map(|record| {
                let id = record.envelope.event_id;
                events.insert(id, record.envelope);
                id
            })
            .collect()
    }

    async fn compare(&self, now: Timestamp) -> Compared {
        LogCompare::new(Arc::clone(&self.edge), self.cloud.clone(), Duration::ZERO)
            .compare_once(now)
            .await
            .expect("compares")
    }
}

#[tokio::test]
async fn an_equal_log_costs_one_request_and_what_is_not_sent_yet_costs_none() {
    let shop = Shop::open().await;
    assert_eq!(shop.compare(in_days(1)).await, Compared::NotYet);
    assert!(shop.cloud.routes().is_empty(), "nothing is asked");

    let sent = shop.send().await;
    assert_eq!(shop.compare(in_days(1)).await, Compared::Equal);
    let asked = std::mem::take(&mut *shop.cloud.asked.lock().expect("lock"));
    let [(route, body)] = asked.as_slice() else {
        panic!("one request: {asked:?}");
    };
    assert_eq!(route, "reconcile/days");
    // Exactly what the cloud's route reads: a count and an end for each day, and nothing else.
    let mut days = body["days"].as_array().expect("days").clone();
    let counted: u64 = days.iter().filter_map(|day| day["events"].as_u64()).sum();
    assert_eq!(usize::try_from(counted), Ok(sent.len()));
    let newest = days.swap_remove(0);
    let keys: Vec<_> = newest.as_object().expect("a day").keys().collect();
    assert_eq!(
        keys,
        ["business_date", "events", "last_event_id", "last_hash"]
    );
    assert_eq!(newest["last_event_id"], json!(sent.last()));
    assert_eq!(newest["last_hash"].as_str().map(str::len), Some(64));
    assert_eq!(body.get("resent"), None, "nothing was sent again");
}

/// The heartbeat says that everything is sent only while nothing waits, and names the last event committed
/// (ADR-0385 decision 4).
#[tokio::test]
async fn a_heartbeat_says_that_everything_is_sent_only_when_it_is() {
    let shop = Shop::open().await;
    assert_eq!(shop.edge.report().await.all_sent, None, "four tables wait");
    let sent = shop.send().await;
    let said = shop.edge.report().await.all_sent.expect("nothing waits");
    assert_eq!(said.last_event_id.as_ref(), sent.last());
    shop.edge
        .seat_table(actor(), TableId::new(Ulid::from_u128(50)), None)
        .await
        .expect("seats");
    assert_eq!(shop.edge.report().await.all_sent, None);
}

/// A batch as the cloud had it: how many events, when, and the age it stated.
type Arrived = (usize, Instant, Option<u64>);

/// A line on which a batch takes its time, and during which the store seats one more table.
struct SlowLine {
    cloud: Cloud,
    edge: Arc<Edge<SqliteStore>>,
    batches: Arc<Mutex<Vec<Arrived>>>,
    /// When the table seated on the way was committed.
    committed: Arc<Mutex<Option<Instant>>>,
}

impl HttpTransport for SlowLine {
    async fn post_json(&self, path: &str, body: Vec<u8>) -> Result<HttpResponse, TransportError> {
        let read: Value = serde_json::from_slice(&body).expect("JSON");
        if let Some(events) = read["events"].as_array() {
            let first = self.batches.lock().expect("lock").is_empty();
            if first {
                let table = TableId::new(Ulid::from_u128(60));
                let seated = self.edge.seat_table(actor(), table, None).await;
                seated.expect("seats");
                *self.committed.lock().expect("lock") = Some(Instant::now());
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let age = read["all_sent"]["age_ms"].as_u64();
            let batch = (events.len(), Instant::now(), age);
            self.batches.lock().expect("lock").push(batch);
        }
        self.cloud.post_json(path, body).await
    }

    async fn post_bytes(
        &self,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> Result<HttpResponse, TransportError> {
        self.cloud.post_bytes(path, content_type, body).await
    }
}

/// What a batch says is about the moment it was closed, not about its arrival (ADR-0385 decision 4): an event
/// committed while it is on its way is later than the instant the cloud works out, and is covered only by the
/// batch that carries it.
#[tokio::test]
async fn a_batch_speaks_of_the_moment_it_was_closed() {
    let shop = Shop::open().await;
    let batches = Arc::new(Mutex::new(Vec::new()));
    let committed = Arc::new(Mutex::new(None));
    let slow = SlowLine {
        cloud: shop.cloud.clone(),
        edge: Arc::clone(&shop.edge),
        batches: Arc::clone(&batches),
        committed: Arc::clone(&committed),
    };
    let link = HttpLink::new(slow, store_id()).for_the_outbox();
    let edge = Arc::clone(&shop.edge);
    EventPublisher::new(edge, link, ReleaseTag::new("v1.0.0"))
        .run(tokio::time::sleep(Duration::from_millis(50)))
        .await;

    let batches = batches.lock().expect("lock").clone();
    let committed = committed.lock().expect("lock").expect("a table was seated");
    let said = |at: usize| {
        let (_, arrived, age) = batches[at];
        let age = Duration::from_millis(age.expect("it was all there was"));
        assert!(age >= cloud_sync_http::REQUEST_TIMEOUT, "the longest way");
        // An instant before this process began cannot be told, and is before the commit all the same.
        arrived.checked_sub(age)
    };
    assert!(batches.len() >= 2, "{batches:?}");
    assert!(said(0).is_none_or(|until| until < committed));
    let carried: usize = batches.iter().map(|(events, ..)| events).sum();
    assert_eq!(carried, shop.cloud.events.lock().expect("lock").len());
    let all = shop.edge.report().await.all_sent.expect("nothing waits");
    assert!(all.looked > committed);
}

#[tokio::test]
async fn todays_events_are_not_compared_until_the_day_is_over() {
    let shop = Shop::open().await;
    shop.send().await;
    shop.compare(SystemClock.now()).await;
    let asked = shop.cloud.asked.lock().expect("lock").clone();
    let today = shop.cloud.events.lock().expect("lock");
    let today = today.values().last().expect("an event").business_date;
    let days = asked[0].1["days"].as_array().expect("days");
    assert!(
        days.iter()
            .all(|day| day["business_date"] != today.to_string())
    );
}

#[tokio::test]
async fn what_the_cloud_lost_is_sent_again_and_only_that() {
    let shop = Shop::open().await;
    let sent = shop.send().await;
    let whole = shop.cloud.events.lock().expect("lock").clone();
    // One in the middle, and the last, which no gap in the chain would show.
    let lost = [sent[1], *sent.last().expect("a last event")];
    for id in lost {
        shop.cloud.lose(id);
    }

    let done = shop.compare(in_days(1)).await;
    assert_eq!(
        done,
        Compared::Differed {
            resent: 2,
            days_left: 0
        }
    );
    let asked = shop.cloud.asked.lock().expect("lock").clone();
    let resent = asked
        .iter()
        .find(|(route, _)| route == "events")
        .expect("a batch");
    let events = resent.1["events"].as_array().expect("events");
    let ids: Vec<_> = events
        .iter()
        .map(|event| event["event_id"].clone())
        .collect();
    assert_eq!(ids, lost.map(|id| json!(id)));
    assert_eq!(
        resent.1.get("all_sent"),
        None,
        "it says nothing of what still waits in the outbox"
    );
    assert_eq!(
        shop.cloud.routes(),
        [
            "reconcile/days",
            "reconcile",
            "events/hello",
            "events",
            "reconcile/days"
        ]
    );
    assert_eq!(asked.last().expect("a last request").1["resent"], 2);
    let held = shop.cloud.events.lock().expect("lock").clone();
    assert_eq!(held, whole, "the events the store committed, link and all");
}

#[tokio::test]
async fn a_day_the_store_no_longer_holds_is_still_compared_and_said_to_be_short() {
    let shop = Shop::open().await;
    let sent = shop.send().await;
    // Retention keeps the newest event alone; the cloud then loses one of the others, and the newest.
    let pruned = shop.store.prune_events(store_id(), in_days(400)).await;
    assert_eq!(usize::try_from(pruned.expect("prune")), Ok(sent.len() - 1));
    shop.cloud.lose(sent[1]);
    shop.cloud.lose(*sent.last().expect("a last event"));

    let done = shop.compare(in_days(1)).await;
    assert_eq!(
        done,
        Compared::Differed {
            resent: 1,
            days_left: 1
        }
    );
    let asked = shop.cloud.asked.lock().expect("lock").clone();
    let last = &asked.last().expect("a last request").1;
    assert_eq!(
        last["resent"], 1,
        "the cloud is told that this is all there is"
    );
}

/// What was sent again is told even when the line went down before it could be: the next comparison finds the
/// day whole, and still says so.
#[tokio::test]
async fn what_was_sent_again_is_told_after_the_line_went_down() {
    let shop = Shop::open().await;
    let sent = shop.send().await;
    shop.cloud.lose(sent[1]);
    let compare = LogCompare::new(Arc::clone(&shop.edge), shop.cloud.clone(), Duration::ZERO);
    *shop.cloud.gone_after_events.lock().expect("lock") = true;
    assert!(compare.compare_once(in_days(1)).await.is_err());
    *shop.cloud.gone_after_events.lock().expect("lock") = false;
    shop.cloud.routes();

    let told = Compared::Differed {
        resent: 1,
        days_left: 0,
    };
    assert_eq!(
        compare.compare_once(in_days(1)).await.expect("compares"),
        told
    );
    let asked = shop.cloud.asked.lock().expect("lock").clone();
    assert_eq!(asked.last().expect("a last request").1["resent"], 1);
    assert_eq!(
        compare.compare_once(in_days(1)).await.expect("compares"),
        Compared::Equal
    );
}
