// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store server's HTTPS port
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decisions 4 to 6).
//!
//! [`StoreLanStatus`] is what the rest of the edge reads: the store's mode, the HTTPS port while it
//! is served, and the root devices are asked to trust. [`run`] keeps it true. Every few seconds it
//! reads the mode from the published `store_lan_tls` node, keeps a current leaf for this machine's
//! names under the intermediate in `store-lan.json` (minting again when a name changes or 30 days
//! remain), and opens the HTTPS port while the mode is `OFFERED` or `REQUIRED` and a leaf exists, or
//! closes it when either stops being true. `OFF` serves no HTTPS at all.
//!
//! TLS 1.3 only, HTTP/1.1 (one long-lived WebSocket per device), with session resumption by both
//! the server's session cache and tickets, so a device pays the full handshake once. A new leaf is
//! served from the next handshake on, without closing the port. Handshakes run beside the accept
//! loop, a bounded number at a time, each with a deadline, so a slow or hostile client never holds
//! up another device.

use core::sync::atomic::{AtomicU8, AtomicU16, Ordering};
use core::time::Duration;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use axum::Router;
use axum::serve::ListenerExt as _;
use pos_proto::store_lan::StoreLanTlsMode;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::crypto::ring::{Ticketer, default_provider};
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::server::{ClientHello, ResolvesServerCert};
use tokio_rustls::rustls::sign::CertifiedKey;
use tokio_rustls::rustls::{ServerConfig, version};
use tokio_rustls::server::TlsStream;

use super::leaf::{self, LanNames, MintedLeaf};
use super::{StoreLanKey, StoredChain, load_chain};

/// How often the mode is read and the leaf checked.
const TICK: Duration = Duration::from_secs(5);
/// How long a client has to finish its handshake.
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);
/// The most handshakes in flight at once, and the most finished connections waiting to be served.
const HANDSHAKES_MAX: usize = 64;

/// The root as a device downloads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootView {
    /// The root, DER.
    pub der: Vec<u8>,
    /// The root, PEM, as the cloud issued it.
    pub pem: String,
    /// The short fingerprint a person compares: eight groups of four upper-case hex digits.
    pub fingerprint: String,
    /// The whole SHA-256, upper-case hex pairs joined by colons.
    pub fingerprint_sha256: String,
}

impl RootView {
    /// The root in `chain`, or `None` when its PEM does not parse.
    #[must_use]
    pub fn of(chain: &StoredChain) -> Option<Self> {
        let der = CertificateDer::from_pem_slice(chain.grant.root_pem.as_bytes()).ok()?;
        let digest = <sha2::Sha256 as sha2::Digest>::digest(der.as_ref());
        let hex: Vec<String> = digest.iter().map(|byte| format!("{byte:02X}")).collect();
        let short: Vec<String> = hex.chunks(2).take(8).map(<[String]>::concat).collect();
        Some(Self {
            der: der.to_vec(),
            pem: chain.grant.root_pem.clone(),
            fingerprint: short.join(" "),
            fingerprint_sha256: hex.join(":"),
        })
    }
}

/// What the edge knows about HTTPS on its LAN right now. Shared by the HTTP layer, `/api/pair/ca`
/// and the heartbeat; written only by [`run`].
#[derive(Debug, Default)]
pub struct StoreLanStatus {
    mode: AtomicU8,
    https_port: AtomicU16,
    root: RwLock<Option<RootView>>,
}

impl StoreLanStatus {
    /// The store's published mode.
    #[must_use]
    pub fn mode(&self) -> StoreLanTlsMode {
        match self.mode.load(Ordering::Relaxed) {
            1 => StoreLanTlsMode::Offered,
            2 => StoreLanTlsMode::Required,
            _ => StoreLanTlsMode::Off,
        }
    }

    /// The HTTPS port, while HTTPS is actually served.
    #[must_use]
    pub fn https_port(&self) -> Option<u16> {
        Some(self.https_port.load(Ordering::Relaxed)).filter(|port| *port != 0)
    }

    /// The root devices are asked to trust, once the store server holds one.
    #[must_use]
    pub fn root(&self) -> Option<RootView> {
        self.root
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Sets the mode. For [`run`], and for a test.
    pub fn set_mode(&self, mode: StoreLanTlsMode) {
        let value = match mode {
            StoreLanTlsMode::Offered => 1,
            StoreLanTlsMode::Required => 2,
            StoreLanTlsMode::Off | StoreLanTlsMode::Unspecified => 0,
        };
        self.mode.store(value, Ordering::Relaxed);
    }

    /// Sets the port HTTPS is served on, `None` when it is not. For [`run`], and for a test.
    pub fn set_https_port(&self, port: Option<u16>) {
        self.https_port.store(port.unwrap_or(0), Ordering::Relaxed);
    }

    /// Sets the root. For [`run`], and for a test.
    pub fn set_root(&self, root: Option<RootView>) {
        *self
            .root
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = root;
    }
}

/// The certificate the HTTPS port presents, swapped in place when a new leaf is minted.
#[derive(Debug, Default)]
struct CurrentLeaf(RwLock<Option<Arc<CertifiedKey>>>);

impl CurrentLeaf {
    fn set(&self, key: Option<Arc<CertifiedKey>>) {
        *self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = key;
    }

    fn get(&self) -> Option<Arc<CertifiedKey>> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl ResolvesServerCert for CurrentLeaf {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.get()
    }
}

fn certified(leaf: &MintedLeaf) -> Option<Arc<CertifiedKey>> {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf.key_pkcs8_der.to_vec()));
    let signing = default_provider().key_provider.load_private_key(key).ok()?;
    Some(Arc::new(CertifiedKey::new(leaf.chain.clone(), signing)))
}

/// The TLS configuration: TLS 1.3 only, HTTP/1.1, resumption by cache and by ticket, presenting
/// whatever leaf `current` holds.
fn tls_config(current: Arc<CurrentLeaf>) -> Option<Arc<ServerConfig>> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(&[&version::TLS13])
        .ok()?
        .with_no_client_auth()
        .with_cert_resolver(current);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config.ticketer = Ticketer::new().ok()?;
    Some(Arc::new(config))
}

/// A TLS listener for `axum::serve`: TCP accepts here, handshakes beside it, finished
/// connections handed over through a bounded queue.
struct TlsListener {
    local: SocketAddr,
    ready: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
}

impl TlsListener {
    fn spawn(listener: TcpListener, config: Arc<ServerConfig>) -> std::io::Result<Self> {
        let local = listener.local_addr()?;
        let (sender, ready) = mpsc::channel(HANDSHAKES_MAX);
        let acceptor = TlsAcceptor::from(config);
        let permits = Arc::new(Semaphore::new(HANDSHAKES_MAX));
        tokio::spawn(async move {
            loop {
                let Ok(permit) = Arc::clone(&permits).acquire_owned().await else {
                    return;
                };
                let (stream, peer) = match listener.accept().await {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        tracing::debug!(%error, "an HTTPS accept failed");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                if sender.is_closed() {
                    return;
                }
                let _ = stream.set_nodelay(true);
                let (acceptor, sender) = (acceptor.clone(), sender.clone());
                tokio::spawn(async move {
                    let _permit = permit;
                    match tokio::time::timeout(HANDSHAKE_DEADLINE, acceptor.accept(stream)).await {
                        Ok(Ok(tls)) => {
                            let _ = sender.send((tls, peer)).await;
                        }
                        Ok(Err(error)) => {
                            tracing::debug!(%error, %peer, "an HTTPS handshake failed");
                        }
                        Err(_elapsed) => tracing::debug!(%peer, "an HTTPS handshake timed out"),
                    }
                });
            }
        });
        Ok(Self { local, ready })
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(ready) => ready,
            // The accept loop has gone, which only happens as the port closes: wait for the
            // shutdown that closes it rather than spin.
            None => core::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.local)
    }
}

/// What [`run`] needs from the store server.
pub struct HttpsPlan {
    /// Where the HTTPS port binds.
    pub bind: SocketAddr,
    /// The store server's own key.
    pub key: StoreLanKey,
    /// The chain file.
    pub chain_path: PathBuf,
    /// The store, whose intermediate the leaf is minted under.
    pub store_id: String,
    /// The pairing address, when set, and the HTTP bind address, for this machine's names.
    pub names_from: (Option<std::net::IpAddr>, std::net::IpAddr),
    /// The names to mint for instead of discovering them: a test, or the demo on loopback.
    pub fixed_names: Option<LanNames>,
}

impl core::fmt::Debug for HttpsPlan {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("HttpsPlan")
            .field("bind", &self.bind)
            .field("chain_path", &self.chain_path)
            .finish_non_exhaustive()
    }
}

impl HttpsPlan {
    /// Whether this is the demonstration store's plan, whose names are fixed rather than found.
    #[must_use]
    pub const fn is_demonstration(&self) -> bool {
        self.fixed_names.is_some()
    }
}

/// An open HTTPS port and how to close it.
struct OpenPort {
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

async fn open(
    bind: SocketAddr,
    current: &Arc<CurrentLeaf>,
    app: &Router,
) -> Option<(OpenPort, u16)> {
    let config = tls_config(Arc::clone(current))?;
    let listener = match TcpListener::bind(bind).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!(%error, %bind, "the HTTPS port could not be opened; serving HTTP only");
            return None;
        }
    };
    let tls = match TlsListener::spawn(listener, config) {
        Ok(tls) => tls,
        Err(error) => {
            tracing::error!(%error, "the HTTPS port could not be read back; serving HTTP only");
            return None;
        }
    };
    let port = tls.local.port();
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let service = app
        .clone()
        .into_make_service_with_connect_info::<SocketAddr>();
    let task = tokio::spawn(async move {
        let served = axum::serve(tls.tap_io(|_io| {}), service)
            .with_graceful_shutdown(async move {
                let _ = stopped.wait_for(|stop| *stop).await;
            })
            .await;
        if let Err(error) = served {
            tracing::error!(%error, "the HTTPS port stopped");
        }
    });
    tracing::info!(%bind, port, "serving HTTPS on the store LAN (ADR-0281)");
    Some((OpenPort { stop, task }, port))
}

async fn close(port: OpenPort) {
    let _ = port.stop.send(true);
    let _ = port.task.await;
}

/// Keeps `status` true and the HTTPS port open while it should be, until `shutdown` is set:
/// `mode` reads the store's published mode, and `app` is what HTTPS serves.
pub async fn run(
    plan: HttpsPlan,
    mode: impl Fn() -> StoreLanTlsMode + Send + 'static,
    app: Router,
    status: Arc<StoreLanStatus>,
    shutdown: tokio::sync::watch::Receiver<bool>,
    now_secs: impl Fn() -> i64 + Send + 'static,
) {
    run_every(TICK, plan, mode, app, status, shutdown, now_secs).await;
}

/// [`run`], reading the mode and checking the leaf every `tick` instead of every five seconds. For
/// a test that changes the mode and would otherwise wait on the wall clock for the next read.
pub async fn run_every(
    tick: Duration,
    plan: HttpsPlan,
    mode: impl Fn() -> StoreLanTlsMode + Send + 'static,
    app: Router,
    status: Arc<StoreLanStatus>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
    now_secs: impl Fn() -> i64 + Send + 'static,
) {
    let current = Arc::new(CurrentLeaf::default());
    let mut minted: Option<(StoredChain, MintedLeaf)> = None;
    let mut port: Option<OpenPort> = None;
    let mut ticks = tokio::time::interval(tick);
    loop {
        tokio::select! {
            _ = ticks.tick() => {}
            _ = shutdown.wait_for(|stop| *stop) => break,
        }
        status.set_mode(mode());
        let chain = load_chain(&plan.chain_path, &plan.key);
        status.set_root(chain.as_ref().and_then(RootView::of));
        minted = refresh_leaf(&plan, chain, minted, &current, now_secs()).await;
        let wanted = status.mode() != StoreLanTlsMode::Off && minted.is_some();
        match (wanted, port.take()) {
            (true, Some(open_port)) => port = Some(open_port),
            (true, None) => {
                if let Some((open_port, number)) = open(plan.bind, &current, &app).await {
                    port = Some(open_port);
                    status.set_https_port(Some(number));
                }
            }
            (false, Some(open_port)) => {
                status.set_https_port(None);
                close(open_port).await;
                tracing::info!("the HTTPS port is closed; serving HTTP only");
            }
            (false, None) => {}
        }
    }
    status.set_https_port(None);
    if let Some(open_port) = port {
        close(open_port).await;
    }
}

/// The leaf to serve: the one held while it still fits the chain and the names, a new one when
/// either changed or 30 days remain, and none without a chain.
async fn refresh_leaf(
    plan: &HttpsPlan,
    chain: Option<StoredChain>,
    held: Option<(StoredChain, MintedLeaf)>,
    current: &CurrentLeaf,
    now_secs: i64,
) -> Option<(StoredChain, MintedLeaf)> {
    let Some(chain) = chain else {
        current.set(None);
        return None;
    };
    let names = match &plan.fixed_names {
        Some(names) => names.clone(),
        None => leaf::discover(plan.names_from.0, plan.names_from.1).await,
    };
    if let Some((held_chain, held_leaf)) = held
        && held_chain == chain
        && !held_leaf.needs_reminting(&names, now_secs)
    {
        return Some((held_chain, held_leaf));
    }
    match leaf::mint(&plan.key, &chain, &plan.store_id, &names, now_secs) {
        Ok(new_leaf) => {
            current.set(certified(&new_leaf));
            tracing::info!(names = ?names.dialled(), "minted this store server's HTTPS certificate");
            Some((chain, new_leaf))
        }
        Err(error) => {
            tracing::warn!(%error, "no HTTPS certificate could be minted; serving HTTP only");
            current.set(None);
            None
        }
    }
}
