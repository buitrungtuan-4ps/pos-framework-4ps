// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a device's request key was used for, so a request sent twice is carried out once
//! ([ADR-0354](../../../docs/adr/0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md)).
//!
//! The row of a key goes into the transaction of the act it was sent for, as [`crate::IntakeLedger`]'s
//! does, so there is never an act without its key nor a key without its act. The answer is written after,
//! when the request's work has ended, because it tells of things no transaction covers.

use core::fmt;
use core::future::Future;

use pos_proto::ids::{DeviceId, EmployeeId, StoreId};
use pos_proto::time::Timestamp;

use crate::error::PortError;
use crate::tx::Transactional;

/// The shortest key a device may send.
const KEY_LEN_MIN: usize = 16;
/// The longest.
const KEY_LEN_MAX: usize = 64;

/// The key a device mints once for each act a person starts: 16 to 64 of `A–Z a–z 0–9 _ -`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestKey(String);

impl RequestKey {
    /// The key `text` is, or `None` where it is not one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
        ((KEY_LEN_MIN..=KEY_LEN_MAX).contains(&text.len()) && text.bytes().all(allowed))
            .then(|| Self(text.to_owned()))
    }

    /// The key as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A keyed hash of a request's method, path and body: whether two requests ask for the same thing. The
/// caller computes it under a secret of its own, because a body can hold an approver's PIN.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RequestFingerprint([u8; 32]);

impl RequestFingerprint {
    /// Wraps a computed hash.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The hash.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for RequestFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RequestFingerprint(..)")
    }
}

/// Which request a key was used for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestRecord {
    /// What was asked for.
    pub fingerprint: RequestFingerprint,
    /// The device that asked.
    pub device_id: DeviceId,
    /// The person signed in on it, or `None` where nobody was.
    pub employee_id: Option<EmployeeId>,
    /// When.
    pub received_at: Timestamp,
}

/// What a request was answered.
#[derive(Clone, PartialEq, Eq)]
pub struct RequestAnswer {
    /// The HTTP status.
    pub status: u16,
    /// The refusal's reason, or `None` for an act carried out.
    pub reason: Option<String>,
    /// What the body is, as the answer's `content-type` said it.
    pub content_type: Option<String>,
    /// The body, or `None` where it is not kept: too long, or able to hold a personal value.
    pub body: Option<String>,
}

/// Leaves the body out, so an answer never reaches a log.
impl fmt::Debug for RequestAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestAnswer")
            .field("status", &self.status)
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

/// A key the store has used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsedKey {
    /// What it was used for.
    pub request: RequestRecord,
    /// What that was answered, or `None` where the store stopped before it could keep it.
    pub answer: Option<RequestAnswer>,
}

/// The store's record of the request keys it has used.
///
/// # Contract
///
/// 1. **`use_key` buffers into the caller's transaction**: the key is used if and only if the act commits.
/// 2. **A used key is refused, not ignored.** Committing a transaction whose key is already used fails
///    with [`PortError::already_exists`] and changes nothing.
/// 3. **The first answer stands.** `keep_answer` for a key that has one, or that was never used, changes
///    nothing.
/// 4. **`forget_keys` forgets the oldest keys first**, at most `limit` of them, and only those received before
///    the given time.
pub trait RequestLedger: Transactional {
    /// Buffers `key`'s row into the caller's transaction.
    ///
    /// # Errors
    ///
    /// [`PortError::internal`] if the row cannot be written down.
    fn use_key(
        &self,
        tx: &mut <Self as Transactional>::Tx,
        store_id: StoreId,
        key: &RequestKey,
        request: &RequestRecord,
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// What `key` was used for and answered, or `None` if it is free.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached, or [`PortError::internal`] if a
    /// stored row cannot be read.
    fn used_key(
        &self,
        store_id: StoreId,
        key: &RequestKey,
    ) -> impl Future<Output = Result<Option<UsedKey>, PortError>> + Send;

    /// Keeps the answer of the act `key` was used for. Whether it was kept.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached.
    fn keep_answer(
        &self,
        store_id: StoreId,
        key: &RequestKey,
        answer: &RequestAnswer,
    ) -> impl Future<Output = Result<bool, PortError>> + Send;

    /// Forgets at most `limit` keys received before `before`, oldest first. How many went.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the store cannot be reached.
    fn forget_keys(
        &self,
        store_id: StoreId,
        before: Timestamp,
        limit: u32,
    ) -> impl Future<Output = Result<u64, PortError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::{RequestAnswer, RequestKey};

    #[test]
    fn a_key_has_a_length_and_an_alphabet() {
        for good in ["0123456789abcdef", "Az09_-Az09_-Az09_-", &"k".repeat(64)] {
            assert_eq!(RequestKey::parse(good).expect("a key").as_str(), good);
        }
        for bad in [
            "",
            "0123456789abcde",
            &"k".repeat(65),
            "0123456789abcde ",
            "0123456789abcdé",
        ] {
            assert_eq!(RequestKey::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn an_answer_prints_without_its_body() {
        let answer = RequestAnswer {
            status: 200,
            reason: None,
            content_type: None,
            body: Some("a body".to_owned()),
        };
        assert!(!format!("{answer:?}").contains("a body"));
    }
}
