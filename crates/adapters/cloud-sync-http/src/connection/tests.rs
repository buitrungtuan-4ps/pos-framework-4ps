// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The kept connection against stand-ins for the cloud on this machine, over real TLS: one that answers,
//! one that refuses, one that swallows what it is sent, one behind a line that goes dead without a word.
//! They run on the real clock, because the sockets do.

#![expect(
    clippy::indexing_slicing,
    reason = "a test that was asked fewer times than it expects should fail where it reads"
)]

use core::future::Future;
use core::net::SocketAddr;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::time::Duration;
use std::io::Read as _;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper::header::{ACCEPT_ENCODING, CONTENT_ENCODING};
use hyper::service::service_fn;
use hyper::{HeaderMap, Method, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

use super::{Again, CloudConnection, CloudRequest, FIRST_PAUSE, LONGEST_PAUSE, ProxyFailures};

const BOTH: &[&[u8]] = &[b"h2", b"http/1.1"];
const LIMIT: Duration = Duration::from_secs(15);

/// One certificate for `localhost`, shared by the stand-ins of a test as the servers of a cell share one.
struct Identity {
    root: CertificateDer<'static>,
    key: Vec<u8>,
}

impl Identity {
    fn new() -> Self {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("a key");
        Self {
            root: made.cert.der().clone(),
            key: made.signing_key.serialize_der(),
        }
    }

    fn connection_to(&self, addresses: &[SocketAddr]) -> CloudConnection {
        let base = url::Url::parse("https://localhost").expect("a URL");
        let mut connection =
            CloudConnection::trusting(&base, core::slice::from_ref(&self.root)).expect("builds");
        connection.addresses = Some(Arc::from(addresses));
        connection
    }
}

/// What a stand-in was asked.
#[derive(Debug, Clone)]
struct Asked {
    path: String,
    headers: HeaderMap,
    body: Vec<u8>,
}

/// An answer, or `None` to break off without one.
type Answer = Pin<Box<dyn Future<Output = Option<(u16, &'static str)>> + Send>>;

#[derive(Clone)]
struct StandIn {
    address: SocketAddr,
    connections: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl StandIn {
    async fn start(identity: &Identity, speaks: &[&[u8]], answer: fn(&str) -> Answer) -> Self {
        let mut config = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("the default versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![identity.root.clone()],
            PrivatePkcs8KeyDer::from(identity.key.clone()).into(),
        )
        .expect("the certificate");
        config.alpn_protocols = speaks.iter().map(|name| name.to_vec()).collect();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let stand_in = Self {
            address: listener.local_addr().expect("bound"),
            connections: Arc::default(),
            asked: Arc::default(),
        };
        let running = stand_in.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                running.connections.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(running.clone().serve(acceptor.clone(), stream, answer));
            }
        });
        stand_in
    }

    async fn serve(self, acceptor: TlsAcceptor, stream: TcpStream, answer: fn(&str) -> Answer) {
        let Ok(tls) = acceptor.accept(stream).await else {
            return;
        };
        let http2 = tls.get_ref().1.alpn_protocol() == Some(b"h2");
        let asked = self.asked;
        let service = service_fn(move |request: Request<Incoming>| {
            let asked = Arc::clone(&asked);
            async move {
                let (parts, body) = request.into_parts();
                let body = body.collect().await.map_err(std::io::Error::other)?;
                let path = parts.uri.path().to_owned();
                asked.lock().expect("asked").push(Asked {
                    path: path.clone(),
                    headers: parts.headers,
                    body: body.to_bytes().to_vec(),
                });
                match answer(&path).await {
                    None => Err(std::io::Error::other("broken off")),
                    Some((status, body)) => Ok(Response::builder()
                        .status(status)
                        .body(Full::new(Bytes::from_static(body.as_bytes())))
                        .expect("an answer")),
                }
            }
        });
        let io = TokioIo::new(tls);
        if http2 {
            let _ended = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                .serve_connection(io, service)
                .await;
        } else {
            let _ended = hyper::server::conn::http1::Builder::new()
                .serve_connection(io, service)
                .await;
        }
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().expect("asked").clone()
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// Answers `200` at once, and `/held` after half a second.
fn well(path: &str) -> Answer {
    let held = path == "/held";
    Box::pin(async move {
        if held {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Some((200, "{}"))
    })
}

/// A line to `to` that carries everything until it is cut, then swallows it and says nothing.
async fn line_to(to: SocketAddr) -> (SocketAddr, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("bound");
    let cut = Arc::new(AtomicBool::new(false));
    let is_cut = Arc::clone(&cut);
    tokio::spawn(async move {
        while let Ok((near, _)) = listener.accept().await {
            let far = TcpStream::connect(to).await.expect("the stand-in");
            let ((near_in, near_out), (far_in, far_out)) = (near.into_split(), far.into_split());
            for (mut from, mut into) in [(near_in, far_out), (far_in, near_out)] {
                let cut = Arc::clone(&is_cut);
                tokio::spawn(async move {
                    let mut buffer = vec![0; 16 * 1024];
                    while let Ok(read @ 1..) = from.read(&mut buffer).await {
                        let carried = buffer.get(..read).unwrap_or_default();
                        if !cut.load(Ordering::SeqCst) && into.write_all(carried).await.is_err() {
                            break;
                        }
                    }
                    // Kept open: a closed socket would be a word.
                    if cut.load(Ordering::SeqCst) {
                        core::future::pending::<()>().await;
                    }
                });
            }
        }
    });
    (address, cut)
}

fn asking(path: &str, again: Again) -> CloudRequest<'_> {
    CloudRequest {
        method: Method::POST,
        path,
        bearer: Some("posdev_fake"),
        content_type: "application/json",
        body: b"{}".to_vec(),
        again,
        answer_limit: 1024,
    }
}

async fn ask(connection: &CloudConnection, path: &str, again: Again) -> Option<u16> {
    let answer = connection.send(&asking(path, again), LIMIT).await;
    answer.ok().map(|answer| answer.status)
}

#[tokio::test]
async fn every_request_travels_on_one_http2_connection() {
    let identity = Identity::new();
    let cloud = StandIn::start(&identity, BOTH, well).await;
    let connection = identity.connection_to(&[cloud.address]);
    let started = Instant::now();
    let answers = tokio::join!(
        ask(&connection, "/held", Again::Never),
        ask(&connection, "/a", Again::Never),
        ask(&connection, "/b", Again::Never),
    );
    assert_eq!(answers, (Some(200), Some(200), Some(200)));
    assert_eq!(ask(&connection, "/c", Again::Never).await, Some(200));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(cloud.connections(), 1);
}

#[tokio::test]
async fn a_cloud_that_speaks_only_http1_keeps_a_connection_for_the_next_request() {
    let identity = Identity::new();
    let cloud = StandIn::start(&identity, &[b"http/1.1"], well).await;
    let connection = identity.connection_to(&[cloud.address]);
    for path in ["/a", "/b", "/c"] {
        assert_eq!(ask(&connection, path, Again::Never).await, Some(200));
    }
    assert_eq!(cloud.connections(), 1, "one after another");
    let both = tokio::join!(
        ask(&connection, "/held", Again::Never),
        ask(&connection, "/d", Again::Never)
    );
    assert_eq!(both, (Some(200), Some(200)));
    assert_eq!(cloud.connections(), 2, "beside the one held open");
}

#[tokio::test]
async fn a_large_json_body_is_sent_compressed_and_a_small_one_is_not() {
    let identity = Identity::new();
    let cloud = StandIn::start(&identity, BOTH, well).await;
    let connection = identity.connection_to(&[cloud.address]);
    let events = format!(r#"{{"events":["{}"]}}"#, "event ".repeat(1_000)).into_bytes();
    for (body, content_type) in [
        (events.clone(), "application/json"),
        (events.clone(), "application/octet-stream"),
        (b"{}".to_vec(), "application/json"),
    ] {
        let request = CloudRequest {
            content_type,
            body,
            ..asking("/events", Again::Never)
        };
        connection.send(&request, LIMIT).await.expect("answered");
    }
    let asked = cloud.asked();
    let packed: Vec<bool> = asked
        .iter()
        .map(|asked| asked.headers.contains_key(CONTENT_ENCODING))
        .collect();
    assert_eq!(packed, [true, false, false]);
    assert!(asked[0].body.len() < events.len() / 10);
    let mut unpacked = Vec::new();
    flate2::read::GzDecoder::new(asked[0].body.as_slice())
        .read_to_end(&mut unpacked)
        .expect("gzip");
    assert_eq!(unpacked, events);
    assert!(
        asked
            .iter()
            .all(|asked| asked.headers[ACCEPT_ENCODING] == "gzip")
    );
}

#[tokio::test]
async fn an_address_that_refuses_is_passed_at_once_and_a_silent_one_after_four_seconds() {
    let identity = Identity::new();
    let cloud = StandIn::start(&identity, BOTH, well).await;
    let refusing = {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        listener.local_addr().expect("bound")
    };
    let started = Instant::now();
    let connection = identity.connection_to(&[refusing, cloud.address]);
    assert_eq!(ask(&connection, "/a", Again::Never).await, Some(200));
    assert!(started.elapsed() < Duration::from_secs(1));

    // It takes the connection and never says a word.
    let swallowing = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let silent = swallowing.local_addr().expect("bound");
    let started = Instant::now();
    let connection = identity.connection_to(&[silent, cloud.address]);
    assert_eq!(ask(&connection, "/b", Again::Never).await, Some(200));
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(4) && took < Duration::from_secs(6),
        "{took:?}"
    );
}

#[tokio::test]
async fn a_connection_that_dies_in_silence_is_left_for_the_other_server() {
    let identity = Identity::new();
    let (first, other) = (
        StandIn::start(&identity, BOTH, well).await,
        StandIn::start(&identity, BOTH, well).await,
    );
    let (line, cut) = line_to(first.address).await;
    let addresses = [line, other.address];

    // A batch has a second try of its own; a read waits for the ping to find the connection dead.
    let (for_a_batch, for_a_read) = (
        identity.connection_to(&addresses),
        identity.connection_to(&addresses),
    );
    for connection in [&for_a_batch, &for_a_read] {
        assert_eq!(ask(connection, "/before", Again::Never).await, Some(200));
    }
    cut.store(true, Ordering::SeqCst);
    let after = |connection: CloudConnection, again| async move {
        let started = Instant::now();
        let answer = ask(&connection, "/after", again).await;
        (answer, started.elapsed())
    };
    let ((batch, batch_took), (read, read_took)) = tokio::join!(
        after(for_a_batch.clone(), Again::AfterSilence),
        after(for_a_read, Again::AfterABreak)
    );
    assert_eq!((batch, read), (Some(200), Some(200)));
    assert!(batch_took < Duration::from_secs(5), "{batch_took:?}");
    assert!(read_took < Duration::from_secs(12), "{read_took:?}");
    assert_eq!(other.asked().len(), 2);

    let started = Instant::now();
    assert_eq!(ask(&for_a_batch, "/next", Again::Never).await, Some(200));
    assert!(started.elapsed() < Duration::from_secs(1), "it stays there");
}

#[tokio::test]
async fn a_connection_that_is_closed_delivers_nothing_afterwards() {
    let identity = Identity::new();
    let cloud = StandIn::start(&identity, BOTH, well).await;
    let connection = identity.connection_to(&[cloud.address]);
    let open = connection.open(cloud.address).await.expect("opens");
    assert_eq!(
        open.get_ref().0.linger().expect("read"),
        Some(Duration::ZERO)
    );
}

#[tokio::test]
async fn a_merely_slow_cloud_gets_one_batch_more_and_not_every_batch_twice() {
    let identity = Identity::new();
    let slow = StandIn::start(&identity, BOTH, |_path| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_secs(4)).await;
            Some((200, "{}"))
        })
    })
    .await;
    let connection = identity.connection_to(&[slow.address]);
    for (batch, seen) in [("/first", 2), ("/second", 3)] {
        assert_eq!(
            ask(&connection, batch, Again::AfterSilence).await,
            Some(200)
        );
        assert_eq!(slow.asked().len(), seen, "{batch}");
    }
    let asked = slow.asked();
    assert_eq!(
        asked[0].body, asked[1].body,
        "the second try says what the first did"
    );
}

/// What a batch says of the outbox counts on this: its second try ends with the request, not later
/// (ADR-0385 decision 4).
#[tokio::test]
async fn a_second_try_lives_no_longer_than_the_request() {
    let identity = Identity::new();
    let silent = StandIn::start(&identity, BOTH, |_path| Box::pin(core::future::pending())).await;
    let connection = identity.connection_to(&[silent.address]);
    let started = Instant::now();
    let limit = Duration::from_secs(5);
    let answer = connection
        .send(&asking("/events", Again::AfterSilence), limit)
        .await;
    assert!(answer.is_err());
    assert!(started.elapsed() < limit + Duration::from_secs(1));
    assert_eq!(silent.asked().len(), 2, "the second try was made");
}

#[tokio::test]
async fn a_request_that_broke_is_sent_again_only_where_it_may_be() {
    let identity = Identity::new();
    let cloud = StandIn::start(&identity, BOTH, |path| {
        let breaks = path != "/well";
        Box::pin(async move { (!breaks).then_some((200, "{}")) })
    })
    .await;
    let connection = identity.connection_to(&[cloud.address]);
    for (path, again, times) in [
        ("/once", Again::Never, 1),
        ("/twice", Again::AfterABreak, 2),
    ] {
        assert_eq!(ask(&connection, "/well", Again::Never).await, Some(200));
        assert_eq!(ask(&connection, path, again).await, None);
        let asked = cloud.asked();
        let sent = asked.iter().filter(|asked| asked.path == path).count();
        assert_eq!(sent, times, "{path}");
    }
}

/// What a proxy says of a cloud that is gone, and what the cloud says itself.
fn gone(_path: &str) -> Answer {
    Box::pin(async { Some((502, "")) })
}

fn refusing(_path: &str) -> Answer {
    Box::pin(async { Some((503, r#"{"error":{"code":503,"status":"UNAVAILABLE"}}"#)) })
}

#[tokio::test]
async fn a_proxy_without_its_cloud_is_left_after_three_answers_and_a_cloud_that_refuses_is_not() {
    let identity = Identity::new();
    let other = StandIn::start(&identity, BOTH, well).await;
    for (answer, after) in [(gone as fn(&str) -> Answer, 200), (refusing, 503)] {
        let first = StandIn::start(&identity, BOTH, answer).await;
        let connection = identity.connection_to(&[first.address, other.address]);
        for _ in 0..3 {
            assert_ne!(ask(&connection, "/a", Again::Never).await, Some(200));
        }
        assert_eq!(ask(&connection, "/a", Again::Never).await, Some(after));

        let alone = identity.connection_to(&[first.address]);
        for _ in 0..5 {
            assert_ne!(ask(&alone, "/a", Again::Never).await, Some(200));
        }
        assert_eq!(first.connections(), 2, "nowhere else to go, so it stays");
    }
}

#[test]
fn the_pause_between_moves_doubles_to_a_minute_with_a_random_part() {
    let mut failures = ProxyFailures::default();
    let mut now = Instant::now();
    let mut nominal = FIRST_PAUSE;
    for _ in 0..8 {
        let moves = (0..3).filter(|_| failures.is_enough(now)).count();
        assert_eq!(moves, 1, "the third in a row");
        assert!(!(0..9).any(|_| failures.is_enough(now)), "not in the pause");
        let until = failures.not_before.expect("a pause");
        assert!(until >= now + nominal / 2 && until <= now + nominal * 3 / 2);
        nominal = (nominal * 2).min(LONGEST_PAUSE);
        failures.in_a_row = 0;
        now = until;
    }
    assert_eq!(nominal, Duration::from_secs(60));
}
