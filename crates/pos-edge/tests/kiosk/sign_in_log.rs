// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The log never says which person signed in, mistyped a PIN, was locked out or left a kiosk (ADR-0117
//! decision 6): standard output is kept by journald on a Linux store.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use serde_json::json;

use super::{MANAGER_PIN, send, store};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("not poisoned")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_log_names_the_device_and_never_the_person() {
    let store = store().await;
    let log = Captured::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // With one subscriber alive, `tracing` asks only the thread that first reaches a log line whether
    // anybody listens, and remembers the answer: a test beside this one, which has none, would silence
    // the line here. With two it asks every subscriber.
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    let _capturing = tracing::subscriber::set_default(subscriber);

    let mut manager = String::new();
    for (token, pin) in [
        (&store.counter, MANAGER_PIN),
        (&store.kiosk, MANAGER_PIN),
        (&store.counter, "0000"),
        (&store.counter, "0000"),
        (&store.counter, "0000"),
        (&store.counter, "0000"),
        (&store.counter, "0000"),
        (&store.counter, "0000"),
    ] {
        let badge = json!({ "code": "MGR-1", "pin": pin });
        let (status, _, body) = send(
            &store.app,
            token,
            "POST",
            "/api/session/sign-in",
            Some(badge),
        )
        .await;
        if status == StatusCode::OK {
            manager = body["employee_id"].as_str().expect("an id").to_owned();
        }
    }
    assert!(!manager.is_empty(), "the manager signed in");
    let log = String::from_utf8(log.0.lock().expect("not poisoned").clone()).expect("text");
    for line in [
        "staff signed in",
        "wrong pin",
        "locked out",
        "kiosk left with a PIN",
    ] {
        assert!(log.contains(line), "`{line}` is not in the log: {log}");
    }
    assert!(!log.contains(&manager), "the log names a person: {log}");
}
