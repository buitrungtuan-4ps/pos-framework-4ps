// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store server's HTTPS port over a real socket (ADR-0281): `OFF` serves nothing, `OFFERED`
//! serves the app over TLS 1.3 to a client that trusts only the store's root, TLS 1.2 is refused,
//! a second connection resumes, and `/api/pair/ca` tells a device all of it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use pos_edge::store_lan::leaf::LanNames;
use pos_edge::store_lan::serve::{HttpsPlan, StoreLanStatus, run_every};
use pos_edge::store_lan::{StoreLanKey, demo, save_chain};
use pos_proto::store_lan::StoreLanTlsMode;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::crypto::ring::default_provider;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, RootCertStore, version};
use tower::ServiceExt as _;

const STORE: &str = "01JSTRE0000000000000000001";

fn now_secs() -> i64 {
    pos_proto::ClockSource::now(&pos_edge::clock::SystemClock)
        .as_milliseconds_since_epoch()
        .div_euclid(1000)
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .expect("a free port")
}

struct Running {
    status: Arc<StoreLanStatus>,
    mode: Arc<AtomicU8>,
    root: CertificateDer<'static>,
    stop: tokio::sync::watch::Sender<bool>,
    _dir: tempfile::TempDir,
}

/// How often the supervisor under test reads the mode: the shipped five seconds made each mode change
/// a wall-clock wait of up to one tick, ten seconds for the test that changes it twice.
const TICK: Duration = Duration::from_millis(50);

/// Starts the supervisor on a loopback port with a throwaway chain, in `mode`.
fn start(mode: StoreLanTlsMode) -> (Running, u16) {
    let dir = tempfile::tempdir().expect("a directory");
    let key = StoreLanKey::ephemeral().expect("a key");
    let chain = demo::throwaway_chain(&key, STORE, now_secs()).expect("a chain");
    let path = dir.path().join("store-lan.json");
    save_chain(&path, &key, &chain.grant).expect("written");
    let root = CertificateDer::from_pem_slice(chain.grant.root_pem.as_bytes())
        .expect("root")
        .into_owned();
    let port = free_port();
    let plan = HttpsPlan {
        bind: SocketAddr::from(([127, 0, 0, 1], port)),
        key,
        chain_path: path,
        store_id: STORE.to_owned(),
        names_from: (None, IpAddr::V4(Ipv4Addr::LOCALHOST)),
        fixed_names: Some(LanNames {
            addresses: [IpAddr::V4(Ipv4Addr::LOCALHOST)].into_iter().collect(),
            host: None,
        }),
    };
    let status = Arc::new(StoreLanStatus::default());
    let mode_cell = Arc::new(AtomicU8::new(encode(mode)));
    let read = Arc::clone(&mode_cell);
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let app = Router::new().route("/healthz", get(|| async { "ok" }));
    tokio::spawn(run_every(
        TICK,
        plan,
        move || decode(read.load(Ordering::Relaxed)),
        app,
        Arc::clone(&status),
        stopped,
        now_secs,
    ));
    (
        Running {
            status,
            mode: mode_cell,
            root,
            stop,
            _dir: dir,
        },
        port,
    )
}

fn encode(mode: StoreLanTlsMode) -> u8 {
    match mode {
        StoreLanTlsMode::Offered => 1,
        StoreLanTlsMode::Required => 2,
        _ => 0,
    }
}

fn decode(value: u8) -> StoreLanTlsMode {
    match value {
        1 => StoreLanTlsMode::Offered,
        2 => StoreLanTlsMode::Required,
        _ => StoreLanTlsMode::Off,
    }
}

async fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..200 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn client(root: &CertificateDer<'static>, tls12_only: bool) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    roots.add(root.clone()).expect("trust the root");
    let versions: &[&'static tokio_rustls::rustls::SupportedProtocolVersion] = if tls12_only {
        &[&version::TLS12]
    } else {
        &[&version::TLS13]
    };
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(versions)
        .expect("versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

async fn get_over_tls(connector: &TlsConnector, port: u16) -> std::io::Result<(String, bool)> {
    let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
    let name = ServerName::try_from("127.0.0.1").expect("a name");
    let mut tls = connector.connect(name, tcp).await?;
    let resumed =
        tls.get_ref().1.handshake_kind() == Some(tokio_rustls::rustls::HandshakeKind::Resumed);
    tls.write_all(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await?;
    let mut answer = String::new();
    tls.read_to_string(&mut answer).await?;
    Ok((answer, resumed))
}

#[tokio::test]
async fn off_serves_no_https_and_offered_serves_tls13_to_a_device_that_trusts_the_root() {
    let (running, port) = start(StoreLanTlsMode::Off);
    wait_for("the root", || running.status.root().is_some()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(running.status.https_port(), None, "OFF opens no port");
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());

    running.mode.store(1, Ordering::Relaxed);
    wait_for("the HTTPS port", || running.status.https_port().is_some()).await;
    assert_eq!(running.status.https_port(), Some(port));
    let connector = client(&running.root, false);
    let (answer, first_resumed) = get_over_tls(&connector, port).await.expect("HTTPS answers");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.ends_with("ok"), "{answer}");
    assert!(!first_resumed);
    let (_, resumed) = get_over_tls(&connector, port)
        .await
        .expect("HTTPS answers again");
    assert!(resumed, "the second connection resumes the first session");

    assert!(
        get_over_tls(&client(&running.root, true), port)
            .await
            .is_err(),
        "TLS 1.2 is refused"
    );

    running.mode.store(0, Ordering::Relaxed);
    wait_for("the port to close", || {
        running.status.https_port().is_none()
    })
    .await;
    let _ = running.stop.send(true);
}

#[tokio::test]
async fn pair_ca_tells_a_device_the_mode_the_port_and_the_root() {
    let (running, port) = start(StoreLanTlsMode::Offered);
    wait_for("the HTTPS port", || running.status.https_port().is_some()).await;
    let router = pos_edge::http::pair_ca::pair_ca_router(Arc::clone(&running.status));

    let answer = router
        .clone()
        .oneshot(
            axum::http::Request::get("/api/pair/ca?format=json")
                .body(axum::body::Body::empty())
                .expect("a request"),
        )
        .await
        .expect("an answer");
    assert_eq!(answer.status(), 200);
    let body = http_body_util::BodyExt::collect(answer.into_body())
        .await
        .expect("a body")
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(json["mode"], "STORE_LAN_TLS_MODE_OFFERED");
    assert_eq!(json["https_port"], port);
    assert_eq!(json["fingerprint"].as_str().map(str::len), Some(39));
    assert_eq!(json["fingerprint_sha256"].as_str().map(str::len), Some(95));
    let pem = json["root_pem"].as_str().expect("the root");
    assert_eq!(
        CertificateDer::from_pem_slice(pem.as_bytes()).expect("PEM"),
        running.root
    );

    for (format, content_type) in [
        ("", "application/x-pem-file"),
        ("?format=der", "application/x-x509-ca-cert"),
        ("?format=mobileconfig", "application/x-apple-aspen-config"),
    ] {
        let answer = router
            .clone()
            .oneshot(
                axum::http::Request::get(format!("/api/pair/ca{format}"))
                    .body(axum::body::Body::empty())
                    .expect("a request"),
            )
            .await
            .expect("an answer");
        assert_eq!(answer.status(), 200, "{format}");
        assert_eq!(
            answer.headers()["content-type"].to_str().ok(),
            Some(content_type),
            "{format}"
        );
        let body = http_body_util::BodyExt::collect(answer.into_body())
            .await
            .expect("a body")
            .to_bytes();
        if format == "?format=der" {
            assert_eq!(body.as_ref(), running.root.as_ref());
        }
        if format == "?format=mobileconfig" {
            let text = String::from_utf8(body.to_vec()).expect("text");
            assert!(text.contains("com.apple.security.root"));
        }
    }
    let _ = running.stop.send(true);
}

#[tokio::test]
async fn pair_ca_answers_json_before_there_is_a_root_and_refuses_a_download() {
    let status = Arc::new(StoreLanStatus::default());
    let router = pos_edge::http::pair_ca::pair_ca_router(status);
    let json = router
        .clone()
        .oneshot(
            axum::http::Request::get("/api/pair/ca?format=json")
                .body(axum::body::Body::empty())
                .expect("a request"),
        )
        .await
        .expect("an answer");
    assert_eq!(json.status(), 200);
    let body = http_body_util::BodyExt::collect(json.into_body())
        .await
        .expect("a body")
        .to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(json["mode"], "STORE_LAN_TLS_MODE_OFF");
    assert!(json["https_port"].is_null() && json["root_pem"].is_null());

    let pem = router
        .oneshot(
            axum::http::Request::get("/api/pair/ca")
                .body(axum::body::Body::empty())
                .expect("a request"),
        )
        .await
        .expect("an answer");
    assert_eq!(pem.status(), 404);
    assert_eq!(
        pem.headers()["pos-error-reason"].to_str().ok(),
        Some("STORE_LAN_ROOT_ABSENT")
    );
}

#[tokio::test]
async fn required_redirects_the_rest_of_http_only_while_https_is_open() {
    let status = Arc::new(StoreLanStatus::default());
    let app = Router::new()
        .route("/api/floor", get(|| async { "floor" }))
        .route("/api/pair/ca", get(|| async { "root" }))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&status),
            pos_edge::store_lan::http_side::http_port_layer,
        ));
    let ask = |path: &'static str| {
        let app = app.clone();
        async move {
            app.oneshot(
                axum::http::Request::get(path)
                    .header("host", "192.168.1.20:8787")
                    .body(axum::body::Body::empty())
                    .expect("a request"),
            )
            .await
            .expect("an answer")
        }
    };

    status.set_mode(StoreLanTlsMode::Required);
    assert_eq!(
        ask("/api/floor").await.status(),
        200,
        "REQUIRED with no HTTPS port open narrows nothing: selling never waits for a certificate"
    );

    status.set_https_port(Some(8443));
    let refused = ask("/api/floor").await;
    assert_eq!(refused.status(), 308);
    assert_eq!(
        refused.headers()["location"].to_str().ok(),
        Some("https://192.168.1.20:8443/api/floor")
    );
    assert_eq!(
        refused.headers()["pos-error-reason"].to_str().ok(),
        Some("STORE_LAN_HTTPS_REQUIRED")
    );
    assert_eq!(ask("/api/pair/ca").await.status(), 200);

    status.set_mode(StoreLanTlsMode::Offered);
    assert_eq!(ask("/api/floor").await.status(), 200, "OFFERED keeps HTTP");
}
