// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The power-cut test's own test: the store killed in the middle of its work, again and again, and then
//! held to the ledger of what it had answered. A kill is not a power cut: gate P5 stays on hardware.

use std::io::{BufRead as _, BufReader, Read as _};
use std::path::Path;
use std::process::{Command, Stdio};

use pos_simulator::power_cut::{check, sell};

/// The simulator. `CARGO_BIN_EXE_*` is fixed at compile time, so a test run from a nextest archive on
/// another machine asks nextest where the binary was extracted.
fn simulator() -> std::ffi::OsString {
    std::env::var_os("NEXTEST_BIN_EXE_pos-simulator")
        .or_else(|| std::env::var_os("NEXTEST_BIN_EXE_pos_simulator"))
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_pos-simulator").into())
}

/// Sells until `lines` answers have come, kills the process, and returns every line it had written.
fn sell_until_killed(database: &Path, lines: usize) -> String {
    let mut store = Command::new(simulator())
        .args(["power-cut", "sell"])
        .arg(database)
        .stdout(Stdio::piped())
        .spawn()
        .expect("starts");
    let mut answers = BufReader::new(store.stdout.take().expect("piped"));
    let mut ledger = String::new();
    for _ in 0..lines {
        assert_ne!(answers.read_line(&mut ledger).expect("reads"), 0, "stopped");
    }
    store.kill().expect("kills");
    answers.read_to_string(&mut ledger).expect("reads the rest");
    store.wait().expect("ends");
    ledger
}

#[tokio::test]
async fn a_store_killed_again_and_again_keeps_every_answer_it_gave() {
    let dir = tempfile::tempdir().expect("temp dir");
    let database = dir.path().join("store.db");
    let mut ledger = String::new();
    for cut in 0..8 {
        ledger.push_str(&sell_until_killed(&database, 5 + 3 * cut));
        // A torn last line has no end, and the next run's first must not join it.
        ledger.truncate(ledger.rfind('\n').map_or(0, |end| end + 1));
        let kept = check(&database, &ledger).await;
        assert!(kept.is_ok(), "after cut {cut}: {kept:?}");
    }
}

#[tokio::test]
async fn the_check_finds_an_answer_the_store_does_not_have() {
    let dir = tempfile::tempdir().expect("temp dir");
    let database = dir.path().join("store.db");
    let mut ledger = Vec::new();
    sell(&database, Some(3), &mut ledger).await.expect("sells");
    let ledger = String::from_utf8(ledger).expect("text");
    assert_eq!(ledger.lines().count(), 6);
    let kept = check(&database, &ledger).await.expect("holds");
    assert!(kept.contains("6 answers, 3 receipts"), "{kept}");

    // A bill the store never heard of, a receipt under another number, and a torn last line.
    let lost = format!("{ledger}opened 00000000000000000000000001\n");
    let refused = check(&database, &lost).await.expect_err("lost");
    assert!(refused.contains("answered this and lost it"), "{refused}");
    let renumbered = ledger.replace(" 3\n", " 4\n");
    assert!(check(&database, &renumbered).await.is_err());
    let torn = format!("{ledger}settled 0000");
    assert!(check(&database, &torn).await.is_ok());
}
