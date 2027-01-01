// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Answers the cloud's proxy compressed
//! ([ADR-0386](../../../../docs/adr/0386-a-store-keeps-one-connection-to-the-cloud.md) decision 6).

use std::io::Read as _;

use crate::wire::TransportError;

/// Unpacks a gzip body of at most `limit` bytes. It stops at the limit, so a small body that unpacks to
/// a huge one costs no more than the limit.
///
/// # Errors
///
/// [`TransportError`] if the body is not gzip or passes the limit.
pub fn unpack(packed: &[u8], limit: usize) -> Result<Vec<u8>, TransportError> {
    let one_more = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    let mut body = Vec::with_capacity(packed.len().saturating_mul(4).min(limit));
    flate2::read::GzDecoder::new(packed)
        .take(one_more)
        .read_to_end(&mut body)
        .map_err(|error| TransportError::new(format!("the answer did not unpack: {error}")))?;
    if body.len() > limit {
        return Err(TransportError::new(format!(
            "the answer unpacks to more than the {limit} bytes this route reads"
        )));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::unpack;

    fn packed(body: &[u8]) -> Vec<u8> {
        let mut packed = Vec::new();
        flate2::read::GzEncoder::new(body, flate2::Compression::fast())
            .read_to_end(&mut packed)
            .expect("packs");
        packed
    }

    #[test]
    fn an_answer_is_unpacked_up_to_its_limit_and_refused_past_it() {
        let body = vec![b'a'; 1_000_000];
        let small = packed(&body);
        assert!(small.len() < 10_000, "a hundredth of its size");
        assert_eq!(unpack(&small, body.len()).expect("fits"), body);
        assert!(unpack(&small, body.len() - 1).is_err());
        assert!(unpack(b"not gzip", 100).is_err());
        let half = small.get(..small.len() / 2).expect("half of it");
        assert!(unpack(half, body.len()).is_err(), "cut short");
    }
}
