// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Bytes as hexadecimal text, and back.

/// Lower-case hex of arbitrary bytes.
///
/// Two callers, both of which need the *same* encoding: the opaque session handle the console sees
/// (a 32-byte hash, not reversible to the token, so exposing it grants no capability), and the
/// artifact signature header, whose lowercase-ness the edge's decoder enforces
/// ([ADR-0092](../../../../docs/adr/0092-artifact-trust-chain.md)).
pub(super) fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

/// Lower-case hex of the SHA-256 of `bytes`, in the shape the release registry stores.
///
/// An **integrity** check only. `ota_releases.sha256` exists to catch a truncated upload or a
/// corrupted blob; what makes an artifact safe to install is the minisign signature, which only the
/// edge verifies ([ADR-0047](../../../../docs/adr/0047-minisign-verification.md)).
pub(super) fn hex_digest(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex_encode(&sha2::Sha256::digest(bytes))
}

/// Parses a 64-character lower/upper-case hex handle back into the 32-byte hash, or `None` if it is
/// not exactly 64 hex digits.
pub(super) fn hex_decode_32(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (slot, pair) in out.iter_mut().zip(bytes.chunks_exact(2)) {
        *slot = (hex_value(pair[0])? << 4) | hex_value(pair[1])?;
    }
    Some(out)
}

/// One hex digit's value, or `None` if the byte is not a hex digit.
fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}
