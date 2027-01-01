// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The one connection a store keeps to its cloud
//! ([ADR-0386](../../../../docs/adr/0386-a-store-keeps-one-connection-to-the-cloud.md)).
//!
//! Every loop of a store shares one [`CloudConnection`]. Over HTTP/2 all their requests, the order
//! request held open included, travel on one TLS connection at the same time. Where the far side or
//! something in between speaks only HTTP/1.1, a few connections are kept and used in turn.
//!
//! # When a connection dies
//!
//! A quiet HTTP/2 connection is asked for a sign of life every [`PING_AFTER`]; with no answer in
//! [`PING_TIMEOUT`] it is given up, and every request on it fails at once instead of waiting for its
//! own timeout. A request that runs out of time also gives its connection up for the requests that
//! follow. A request that was never sent, and a read that broke on a kept connection, is tried once
//! more on a new one: nothing else is, because the cloud may already have acted on it.

use core::fmt;
use core::time::Duration;
use std::io::Read as _;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::{http1, http2};
use hyper::header::{
    ACCEPT_ENCODING, AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, HOST, HeaderValue,
};
use hyper::{Method, Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, RootCertStore};

use crate::packed::unpack;
use crate::wire::{
    CONNECT_FAILED, HttpResponse, NO_ADDRESSES, RESOLVE_FAILED, TIMED_OUT, TLS_HANDSHAKE_FAILED,
    TransportError,
};

/// How long a connection may be silent before the cloud is asked for a sign of life.
const PING_AFTER: Duration = Duration::from_secs(5);

/// How long that sign may take.
const PING_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one address of the cloud may take to accept a connection and finish its TLS handshake
/// before the next address is tried.
const ADDRESS_TIMEOUT: Duration = Duration::from_secs(4);

/// The most unused HTTP/1.1 connections kept.
const MAX_IDLE_HTTP1: usize = 4;

/// The smallest JSON body worth compressing: below it the saving is less than one packet.
const COMPRESS_FROM_BYTES: usize = 1024;

/// How long an event batch waits for its answer before it is also sent on a new connection.
const SECOND_TRY_AFTER: Duration = Duration::from_secs(3);

/// How many answers in a row from a proxy whose cloud is gone make the store try the next address.
const PROXY_FAILURES: u32 = 3;

/// The pause after leaving a server for that reason, before it may be done again: the first, and the
/// longest it doubles to.
const FIRST_PAUSE: Duration = Duration::from_secs(5);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

/// The roots a client of the cloud trusts: the bundled Mozilla set, and `extra` beside it.
#[must_use]
pub fn trust_store(extra: &[CertificateDer<'static>]) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.add_parsable_certificates(extra.iter().cloned());
    roots
}

/// Whether a request may be sent a second time, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Only if it never left: the cloud may have acted on it.
    Never,
    /// Also when its connection broke: a read, or something the cloud does once however often it is
    /// asked.
    AfterABreak,
    /// Also on a new connection when no answer came in [`SECOND_TRY_AFTER`]: an event batch alone. The
    /// cloud stores an event once.
    AfterSilence,
}

/// One request to the cloud.
#[derive(Debug, Clone)]
pub struct CloudRequest<'a> {
    /// The method.
    pub method: Method,
    /// The path, with its query when it has one.
    pub path: &'a str,
    /// The credential sent as a bearer token, where the route wants one.
    pub bearer: Option<&'a str>,
    /// The body's type; not sent with an empty body.
    pub content_type: &'a str,
    /// The body, as the cloud reads it.
    pub body: Vec<u8>,
    /// Whether it may be sent again.
    pub again: Again,
    /// The most a compressed answer may unpack to.
    pub answer_limit: usize,
}

/// The kept connection to one cloud. Cheap to clone: every clone shares it.
#[derive(Clone)]
pub struct CloudConnection {
    host: Arc<str>,
    port: u16,
    tls: TlsConnector,
    kept: Arc<Mutex<Kept>>,
    /// Held while dialling, so requests that start together open one connection and not one each.
    dialling: Arc<tokio::sync::Mutex<()>>,
    /// The addresses to use in place of the name's own.
    #[cfg(test)]
    addresses: Option<Arc<[SocketAddr]>>,
}

/// What the store knows of its connections.
struct Kept {
    http2: Option<Open<http2::SendRequest<Full<Bytes>>>>,
    idle_http1: Vec<Open<http1::SendRequest<Full<Bytes>>>>,
    /// The address to try last: the one whose connection was given up last.
    avoid: Option<SocketAddr>,
    /// Whether the cloud's name had more than one address when it was last resolved.
    several: bool,
    /// Whether the last event batch was answered within [`SECOND_TRY_AFTER`]. While it was not, no batch
    /// is sent twice, so a cloud that is merely slow does not get twice the load.
    prompt: bool,
    proxy: ProxyFailures,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            http2: None,
            idle_http1: Vec::new(),
            avoid: None,
            several: false,
            prompt: true,
            proxy: ProxyFailures::default(),
        }
    }
}

/// Counts the answers of a proxy in front of a cloud that does not answer, and says when to leave it.
struct ProxyFailures {
    in_a_row: u32,
    pause: Duration,
    not_before: Option<Instant>,
}

impl Default for ProxyFailures {
    fn default() -> Self {
        Self {
            in_a_row: 0,
            pause: FIRST_PAUSE,
            not_before: None,
        }
    }
}

impl ProxyFailures {
    /// Whether this one is the time to leave. The pause until the next has a random part, so a fleet does
    /// not move in step; it holds back the move alone, never a request.
    fn is_enough(&mut self, now: Instant) -> bool {
        self.in_a_row = self.in_a_row.saturating_add(1);
        if self.in_a_row < PROXY_FAILURES || self.not_before.is_some_and(|until| now < until) {
            return false;
        }
        self.in_a_row = 0;
        self.not_before = Some(now + self.pause / 2 + random_up_to(self.pause));
        self.pause = (self.pause * 2).min(LONGEST_PAUSE);
        true
    }
}

/// A connection, where it goes, and a mark that tells it from every other.
#[derive(Clone)]
struct Open<S> {
    sender: S,
    route: Route,
}

#[derive(Clone)]
struct Route {
    address: SocketAddr,
    mark: Arc<()>,
}

enum Link {
    Http2(Open<http2::SendRequest<Full<Bytes>>>),
    Http1(Open<http1::SendRequest<Full<Bytes>>>),
}

impl Link {
    const fn route(&self) -> &Route {
        match self {
            Self::Http2(open) => &open.route,
            Self::Http1(open) => &open.route,
        }
    }
}

/// Why one attempt failed, and whether the request never left.
struct Broken {
    error: TransportError,
    unsent: bool,
}

impl From<TransportError> for Broken {
    fn from(error: TransportError) -> Self {
        Self {
            error,
            unsent: false,
        }
    }
}

impl fmt::Debug for CloudConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudConnection")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl CloudConnection {
    /// A connection to `base`, opened by the first request, trusting the bundled Mozilla roots and
    /// `extra_roots`: the roots of a private CA, added to the bundled set and never in its place.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if `base` is not an `https` URL with a host, or the `ring` provider cannot
    /// supply the safe default TLS versions.
    pub fn trusting(
        base: &url::Url,
        extra_roots: &[CertificateDer<'static>],
    ) -> Result<Self, TransportError> {
        if base.scheme() != "https" {
            return Err(TransportError::new("the cloud base URL must use https"));
        }
        let host = base
            .host_str()
            .ok_or_else(|| TransportError::new("the cloud base URL has no host"))?;
        // `ring` by name, so no other provider can slip in through feature unification (ADR-0038).
        let mut tls = ClientConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|error| {
            TransportError::new(format!(
                "the ring provider rejected the safe defaults: {error}"
            ))
        })?
        .with_root_certificates(trust_store(extra_roots))
        .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(Self {
            host: Arc::from(host),
            port: base.port_or_known_default().unwrap_or(443),
            tls: TlsConnector::from(Arc::new(tls)),
            kept: Arc::default(),
            dialling: Arc::default(),
            #[cfg(test)]
            addresses: None,
        })
    }

    /// Closes the connection once what is under way on it has ended. The next request opens a new one.
    pub fn close(&self) {
        let mut kept = self.lock();
        kept.http2 = None;
        kept.idle_http1.clear();
    }

    /// Sends `request` and reads the whole answer, all within `timeout`.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if the cloud could not be reached or did not answer in time. An answer
    /// that is not a success is not an error here.
    pub async fn send(
        &self,
        request: &CloudRequest<'_>,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        let used = Mutex::new(None);
        let answer = async {
            if request.again == Again::AfterSilence {
                // On the heap: a TLS handshake under way is some 16 kB, which every caller would carry.
                Box::pin(self.send_batch(request, &used)).await
            } else {
                Box::pin(self.send_once(request, &used)).await
            }
        };
        if let Ok(answer) = tokio::time::timeout(timeout, answer).await {
            return answer;
        }
        let used = used.into_inner().unwrap_or_else(PoisonError::into_inner);
        if let Some(route) = used {
            self.give_up(&route);
        }
        Err(TransportError::new(TIMED_OUT))
    }

    /// An event batch: also sent on a new connection when the first has said nothing for
    /// [`SECOND_TRY_AFTER`], once, and the first answer counts.
    async fn send_batch(
        &self,
        request: &CloudRequest<'_>,
        used: &Mutex<Option<Route>>,
    ) -> Result<HttpResponse, TransportError> {
        let first = self.send_once(request, used);
        tokio::pin!(first);
        let twice = self.lock().prompt;
        tokio::select! {
            answer = &mut first => {
                self.lock().prompt = true;
                return answer;
            }
            () = tokio::time::sleep(SECOND_TRY_AFTER) => self.lock().prompt = false,
        }
        if !twice {
            return first.await;
        }
        let second = async {
            let silent = used
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map(|route| route.address);
            let mut link = self.dial(silent).await?;
            let answer = self.exchange(request, &mut link).await;
            answer.map(|answer| (link, answer))
        };
        tokio::pin!(second);
        tokio::select! {
            answer = &mut first => match answer {
                Ok(answer) => return Ok(answer),
                Err(error) => {
                    let (link, answer) = second.await.map_err(|_: Broken| error)?;
                    self.replace(link, used);
                    return Ok(answer);
                }
            },
            answered = &mut second => if let Ok((link, answer)) = answered {
                self.replace(link, used);
                return Ok(answer);
            },
        }
        first.await
    }

    /// Keeps the connection a second try was answered on, in the place of the silent one.
    fn replace(&self, link: Link, used: &Mutex<Option<Route>>) {
        let silent = used.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(route) = silent {
            self.give_up(&route);
        }
        self.keep(link);
    }

    async fn send_once(
        &self,
        request: &CloudRequest<'_>,
        used: &Mutex<Option<Route>>,
    ) -> Result<HttpResponse, TransportError> {
        let mut second = false;
        loop {
            let (mut link, was_open) = self.link().await?;
            *used.lock().unwrap_or_else(PoisonError::into_inner) = Some(link.route().clone());
            match self.exchange(request, &mut link).await {
                Ok(answer) => {
                    let leave = self.is_the_proxys_failure(&answer);
                    if leave {
                        self.give_up(link.route());
                    } else {
                        self.keep(link);
                    }
                    return Ok(answer);
                }
                Err(broken) => {
                    self.give_up(link.route());
                    let may = broken.unsent || request.again != Again::Never;
                    if second || !was_open || !may {
                        return Err(broken.error);
                    }
                    second = true;
                }
            }
        }
    }

    /// One request and its answer on one connection.
    async fn exchange(
        &self,
        request: &CloudRequest<'_>,
        link: &mut Link,
    ) -> Result<HttpResponse, Broken> {
        let message = self.message(request, matches!(link, Link::Http2(_)))?;
        let sent = match link {
            Link::Http2(open) => open.sender.try_send_request(message).await,
            Link::Http1(open) => {
                // Its last answer may only just have been read. One that is not ready again has closed,
                // and the send below says that nothing left.
                let _ignored = open.sender.ready().await;
                open.sender.try_send_request(message).await
            }
        };
        let response = sent.map_err(|mut refused| Broken {
            unsent: refused.take_message().is_some(),
            error: TransportError::new(format!(
                "sending the request failed: {}",
                refused.into_error()
            )),
        })?;
        Ok(read_answer(response, request.answer_limit).await?)
    }

    /// Something to send on, and whether it was already open.
    async fn link(&self) -> Result<(Link, bool), TransportError> {
        if let Some(link) = self.open_link() {
            return Ok((link, true));
        }
        let _one_at_a_time = self.dialling.lock().await;
        if let Some(link) = self.open_link() {
            return Ok((link, true));
        }
        let avoid = self.lock().avoid;
        let link = self.dial(avoid).await?;
        if let Link::Http2(open) = &link {
            self.lock().http2 = Some(open.clone());
        }
        Ok((link, false))
    }

    fn open_link(&self) -> Option<Link> {
        let mut kept = self.lock();
        if let Some(open) = kept.http2.take() {
            if !open.sender.is_closed() {
                kept.http2 = Some(open.clone());
                return Some(Link::Http2(open));
            }
            kept.avoid = Some(open.route.address);
        }
        kept.idle_http1.retain(|open| !open.sender.is_closed());
        kept.idle_http1.pop().map(Link::Http1)
    }

    /// Keeps `link` for the next request.
    fn keep(&self, link: Link) {
        let mut kept = self.lock();
        match link {
            Link::Http2(open) if kept.http2.is_none() && !open.sender.is_closed() => {
                kept.http2 = Some(open);
            }
            Link::Http1(open)
                if !open.sender.is_closed() && kept.idle_http1.len() < MAX_IDLE_HTTP1 =>
            {
                kept.idle_http1.push(open);
            }
            Link::Http1(_) | Link::Http2(_) => {}
        }
    }

    /// Opens a new connection for the next request, and tries this one's address last. What is still
    /// under way on it is left to finish or fail by itself.
    fn give_up(&self, route: &Route) {
        let mut kept = self.lock();
        if kept
            .http2
            .as_ref()
            .is_some_and(|open| !Arc::ptr_eq(&open.route.mark, &route.mark))
        {
            return; // Another request has already moved on.
        }
        kept.http2 = None;
        kept.idle_http1.clear();
        kept.avoid = Some(route.address);
    }

    /// Whether `answer` is one more from a proxy in front of a cloud that is gone, and enough of them to
    /// leave it for another address. The cloud's own refusals never count: they carry its error body, and
    /// another server would refuse as well.
    fn is_the_proxys_failure(&self, answer: &HttpResponse) -> bool {
        let mut kept = self.lock();
        if !matches!(answer.status, 502..=504) || is_the_clouds_own(&answer.body) {
            kept.proxy = ProxyFailures::default();
            return false;
        }
        kept.several && kept.proxy.is_enough(Instant::now())
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a connection to the first address of the cloud's name that answers, `last` after all the
    /// others. The name is resolved every time.
    async fn dial(&self, last: Option<SocketAddr>) -> Result<Link, TransportError> {
        let mut addresses = self.resolve().await?;
        addresses.sort_by_key(|address| Some(*address) == last);
        self.lock().several = addresses.len() > 1;
        let mut failure = TransportError::new(NO_ADDRESSES);
        for address in addresses {
            match tokio::time::timeout(ADDRESS_TIMEOUT, self.open(address)).await {
                Ok(Ok(tls)) => return start(tls, address).await,
                Ok(Err(error)) => failure = error,
                Err(_elapsed) => failure = TransportError::new(TIMED_OUT),
            }
        }
        Err(failure)
    }

    async fn resolve(&self) -> Result<Vec<SocketAddr>, TransportError> {
        #[cfg(test)]
        if let Some(addresses) = &self.addresses {
            return Ok(addresses.to_vec());
        }
        tokio::net::lookup_host((&*self.host, self.port))
            .await
            .map(Iterator::collect)
            .map_err(|error| TransportError::new(format!("{RESOLVE_FAILED}: {error}")))
    }

    /// Connects to one address and finishes its TLS handshake.
    async fn open(&self, address: SocketAddr) -> Result<TlsStream<TcpStream>, TransportError> {
        let stream = TcpStream::connect(address)
            .await
            .map_err(|error| TransportError::new(format!("{CONNECT_FAILED}: {error}")))?;
        // Small requests share the connection; none should wait for another's acknowledgement. And when a
        // dead one is closed, what it still held is thrown away: otherwise the system goes on trying to
        // deliver it, and a batch that says "this is all there was" could arrive minutes late.
        stream
            .set_nodelay(true)
            .and_then(|()| stream.set_zero_linger())
            .map_err(|error| TransportError::new(format!("{CONNECT_FAILED}: {error}")))?;
        // SNI and certificate verification bind to the hostname, not the dialled address.
        let server_name = ServerName::try_from(self.host.to_string()).map_err(|_ignored| {
            TransportError::new("the cloud host is not a valid TLS server name")
        })?;
        self.tls
            .connect(server_name, stream)
            .await
            .map_err(|error| TransportError::new(format!("{TLS_HANDSHAKE_FAILED}: {error}")))
    }

    fn message(
        &self,
        request: &CloudRequest<'_>,
        http2: bool,
    ) -> Result<Request<Full<Bytes>>, TransportError> {
        let failed = |error: &dyn fmt::Display| {
            TransportError::new(format!("building the request failed: {error}"))
        };
        let mut builder = Request::builder()
            .method(request.method.clone())
            .header(ACCEPT_ENCODING, "gzip");
        builder = if http2 {
            builder.uri(format!("https://{}{}", self.host, request.path))
        } else {
            builder.uri(request.path).header(HOST, &*self.host)
        };
        if let Some(bearer) = request.bearer {
            let mut value = HeaderValue::try_from(format!("Bearer {bearer}"))
                .map_err(|error| failed(&error))?;
            // Never indexed by the header compression, and never printed.
            value.set_sensitive(true);
            builder = builder.header(AUTHORIZATION, value);
        }
        if !request.body.is_empty() {
            builder = builder.header(CONTENT_TYPE, request.content_type);
        }
        let packed = (request.content_type == "application/json"
            && request.body.len() >= COMPRESS_FROM_BYTES)
            .then(|| pack(&request.body))
            .transpose()
            .map_err(|error| failed(&error))?;
        let body = if let Some(packed) = packed {
            builder = builder.header(CONTENT_ENCODING, "gzip");
            packed
        } else {
            request.body.clone()
        };
        builder
            .body(Full::new(Bytes::from(body)))
            .map_err(|error| failed(&error))
    }
}

/// Speaks the protocol the handshake agreed on.
async fn start(tls: TlsStream<TcpStream>, address: SocketAddr) -> Result<Link, TransportError> {
    let failed =
        |error: hyper::Error| TransportError::new(format!("the HTTP handshake failed: {error}"));
    let route = Route {
        address,
        mark: Arc::default(),
    };
    if tls.get_ref().1.alpn_protocol() != Some(b"h2") {
        let (sender, connection) = http1::handshake(TokioIo::new(tls)).await.map_err(failed)?;
        tokio::spawn(async move {
            let _ignored = connection.await;
        });
        return Ok(Link::Http1(Open { sender, route }));
    }
    let (sender, connection) = http2::Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        .keep_alive_interval(PING_AFTER)
        .keep_alive_timeout(PING_TIMEOUT)
        .keep_alive_while_idle(true)
        .handshake(TokioIo::new(tls))
        .await
        .map_err(failed)?;
    tokio::spawn(async move {
        let _ignored = connection.await;
    });
    Ok(Link::Http2(Open { sender, route }))
}

/// Whether an answer carries the cloud's own error body: `{"error":{"status":"UNAVAILABLE",…}}`.
fn is_the_clouds_own(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body).is_ok_and(|body| {
        body.pointer("/error/status")
            .is_some_and(serde_json::Value::is_string)
    })
}

/// A random time from nothing to `most`; nothing when the OS gives no entropy.
fn random_up_to(most: Duration) -> Duration {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_err() {
        return Duration::ZERO;
    }
    most.saturating_mul(u32::from_le_bytes(bytes) >> 16) / (1 << 16)
}

fn pack(body: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut packed = Vec::with_capacity(body.len() / 4);
    flate2::read::GzEncoder::new(body, flate2::Compression::fast()).read_to_end(&mut packed)?;
    Ok(packed)
}

async fn read_answer(
    response: Response<hyper::body::Incoming>,
    limit: usize,
) -> Result<HttpResponse, TransportError> {
    let status = response.status().as_u16();
    let packed = response
        .headers()
        .get(CONTENT_ENCODING)
        .is_some_and(|encoding| encoding.as_bytes().eq_ignore_ascii_case(b"gzip"));
    // A value that is not valid UTF-8 is dropped rather than failing the answer: a header the caller
    // does not read must not be able to break a fetch.
    let headers = response
        .headers()
        .iter()
        .filter_map(|(name, value)| {
            let text = value.to_str().ok()?;
            Some((name.as_str().to_ascii_lowercase(), text.to_owned()))
        })
        .collect();
    let body = response
        .into_body()
        .collect()
        .await
        .map_err(|error| TransportError::new(format!("reading the response body failed: {error}")))?
        .to_bytes();
    let body = if packed {
        unpack(&body, limit)?
    } else {
        body.to_vec()
    };
    Ok(HttpResponse {
        status,
        body,
        headers,
    })
}

#[cfg(test)]
mod tests;
