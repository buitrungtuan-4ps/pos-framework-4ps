// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What an archived store-month looks like in the object store
//! ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)
//! decision 4).
//!
//! A run is parts and a manifest under `<prefix>/v1/<tenant>/<store>/<YYYY-MM>/<run>/`. Each part
//! is gzip JSON Lines: one stored envelope per line, its bytes exactly as the log held them. The
//! manifest names each part with its event count and SHA-256, and is written last, so a run with no
//! manifest never happened. Plain formats on purpose: an archive must stay readable by ordinary
//! tools long after this code has changed.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use pos_ports::BlobKey;
use store_postgres::{ArchiveMonth, StoredEvent};

/// The manifest's `format`.
pub const FORMAT: &str = "pos-events-jsonl-gz/v1";

/// One part of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartEntry {
    /// The part's key.
    pub key: String,
    /// Events in it.
    pub events: u64,
    /// SHA-256 of the gzip bytes, lowercase hexadecimal.
    pub sha256: String,
    /// Its first `event_id`.
    pub first_event_id: String,
    /// Its last `event_id`.
    pub last_event_id: String,
}

/// A run's manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Always [`FORMAT`].
    pub format: String,
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// `YYYY-MM`.
    pub month: String,
    /// The run.
    pub run_id: String,
    /// Events across every part.
    pub events: u64,
    /// The highest receipt number among the run's settled bills.
    pub max_receipt_number: Option<i64>,
    /// The parts, in the order they were written.
    pub parts: Vec<PartEntry>,
}

/// Where a run lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunPlace {
    prefix: String,
}

impl RunPlace {
    /// The run directory of `tenant_id`'s `store_id` for `month`, run `run_id`, under `prefix`.
    #[must_use]
    pub fn new(
        prefix: &str,
        tenant_id: &str,
        store_id: &str,
        month: ArchiveMonth,
        run_id: &str,
    ) -> Self {
        Self {
            prefix: format!(
                "{prefix}/v1/{tenant_id}/{store_id}/{:04}-{:02}/{run_id}",
                month.year(),
                month.month()
            ),
        }
    }

    /// The key of part `index`.
    ///
    /// # Errors
    ///
    /// A message if the key is not one the object store accepts.
    pub fn part(&self, index: usize) -> Result<BlobKey, String> {
        BlobKey::parse(&format!("{}/part-{index:04}.jsonl.gz", self.prefix))
            .map_err(|error| error.to_string())
    }

    /// The manifest's key.
    ///
    /// # Errors
    ///
    /// A message if the key is not one the object store accepts.
    pub fn manifest(&self) -> Result<BlobKey, String> {
        BlobKey::parse(&format!("{}/manifest.json", self.prefix)).map_err(|error| error.to_string())
    }
}

/// Encodes `events` as one gzip JSON Lines part.
///
/// # Errors
///
/// A message if compression fails.
pub fn encode_part(events: &[StoredEvent]) -> Result<Vec<u8>, String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    for event in events {
        encoder
            .write_all(event.envelope.as_bytes())
            .and_then(|()| encoder.write_all(b"\n"))
            .map_err(|error| error.to_string())?;
    }
    encoder.finish().map_err(|error| error.to_string())
}

/// The lines of a part, after checking it against its entry.
///
/// # Errors
///
/// A message if the bytes do not match the entry's SHA-256 or count, or do not decompress.
pub fn decode_part(bytes: &[u8], entry: &PartEntry) -> Result<Vec<String>, String> {
    if sha256_hex(bytes) != entry.sha256 {
        return Err(format!("{} does not match its SHA-256", entry.key));
    }
    let mut text = String::new();
    GzDecoder::new(bytes)
        .read_to_string(&mut text)
        .map_err(|error| format!("{} does not decompress: {error}", entry.key))?;
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if u64::try_from(lines.len()).ok() != Some(entry.events) {
        return Err(format!(
            "{} holds {} events, its manifest says {}",
            entry.key,
            lines.len(),
            entry.events
        ));
    }
    Ok(lines)
}

/// Lowercase hexadecimal SHA-256.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use core::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// The receipt number of a settled bill's envelope, if it is one.
#[must_use]
pub fn receipt_number(envelope: &str) -> Option<i64> {
    #[derive(Deserialize)]
    struct Data {
        receipt_number: Option<i64>,
    }
    #[derive(Deserialize)]
    struct Envelope {
        event_type: String,
        data: Option<Data>,
    }
    if !envelope.contains("billing.bill.settled") {
        return None;
    }
    let parsed: Envelope = serde_json::from_str(envelope).ok()?;
    if parsed.event_type == "billing.bill.settled" {
        parsed.data?.receipt_number
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, envelope: &str) -> StoredEvent {
        StoredEvent {
            business_date: "2031-04-01".to_owned(),
            event_id: id.to_owned(),
            envelope: envelope.to_owned(),
        }
    }

    #[test]
    fn a_part_round_trips_byte_for_byte_and_is_checked() {
        let events = [
            event("a", r#"{"event_id":"a","data":{"x":1}}"#),
            event("b", r#"{"event_id":"b","data":{ "spaced" : true }}"#),
        ];
        let bytes = encode_part(&events).expect("encode");
        let entry = PartEntry {
            key: "k".to_owned(),
            events: 2,
            sha256: sha256_hex(&bytes),
            first_event_id: "a".to_owned(),
            last_event_id: "b".to_owned(),
        };
        let lines = decode_part(&bytes, &entry).expect("decode");
        assert_eq!(
            lines,
            events
                .iter()
                .map(|e| e.envelope.clone())
                .collect::<Vec<_>>(),
            "the stored bytes, whitespace and all"
        );

        let mut tampered = bytes.clone();
        if let Some(last) = tampered.last_mut() {
            *last ^= 1;
        }
        assert!(
            decode_part(&tampered, &entry).is_err(),
            "a changed byte is caught"
        );
        let short = PartEntry { events: 3, ..entry };
        assert!(
            decode_part(&bytes, &short).is_err(),
            "a wrong count is caught"
        );
    }

    #[test]
    fn the_receipt_number_is_read_only_from_a_settled_bill() {
        assert_eq!(
            receipt_number(r#"{"event_type":"billing.bill.settled","data":{"receipt_number":42}}"#),
            Some(42)
        );
        assert_eq!(
            receipt_number(
                r#"{"event_type":"sales.order.closed","data":{"note":"billing.bill.settled","receipt_number":42}}"#
            ),
            None
        );
        assert_eq!(
            receipt_number(r#"{"event_type":"billing.bill.settled","data":{}}"#),
            None
        );
    }

    #[test]
    fn keys_follow_the_layout() {
        let place = RunPlace::new(
            "events",
            "01TENANT",
            "01STORE",
            ArchiveMonth::new(2031, 4).expect("month"),
            "1700",
        );
        assert_eq!(
            place.part(3).expect("key").as_str(),
            "events/v1/01TENANT/01STORE/2031-04/1700/part-0003.jsonl.gz"
        );
        assert_eq!(
            place.manifest().expect("key").as_str(),
            "events/v1/01TENANT/01STORE/2031-04/1700/manifest.json"
        );
    }
}
