// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order relay's transport and its routes, and the recipient a relayed delivery order names, read from the
//! store's own `GET /sync/stores/{store_id}/subjects/{subject_id}`
//! ([ADR-0215](../../../../docs/adr/0215-a-delivery-order-names-its-vendor.md) decision 3). The
//! answer is personal data: it becomes a [`SubjectRecord`] and nothing of it reaches a log.

use std::collections::BTreeMap;

use pos_ports::subject_store::SubjectRecord;
use pos_proto::ids::{StoreId, SubjectId};
use pos_proto::time::Timestamp;
use serde::Deserialize;

use cloud_sync_http::{Again, HttpResponse};

use super::{CloudHttpClient, RELAY_REQUEST_TIMEOUT};
use crate::delivery_answers::{AnswerBody, AnswerTransport, Posted};
use crate::held_request::{CONFIG_VERSION_HEADER, HeldRequest};
use crate::relay_client::{PendingOrderDto, RelayTransport, RelayTransportError, StoreOutcome};

/// The field [`RelayTransport`]: pulls the store's parked orders and acks each outcome over HTTPS
/// ([ADR-0061](../../../../docs/adr/0061-order-relay.md), [ADR-0087](../../../../docs/adr/0087-edge-relay-and-event-publish.md)).
///
/// Outbound-only, like every other rail the store runs: the cloud never dials the shop. The pull is a
/// long-poll — the cloud holds it open until an order arrives or its cap elapses — so this transport
/// carries [`RELAY_REQUEST_TIMEOUT`] rather than the client's ordinary one. Both routes require the
/// store key to hold the `relay_orders` scope alongside `read_config`; a key without it is answered
/// `403`, which surfaces here as an ordinary transport failure the loop backs off from (ADR-0087).
#[derive(Debug, Clone)]
pub struct RelayHttpTransport {
    pub(super) client: CloudHttpClient,
    store_id: StoreId,
    /// What each pull says of the configuration, and who hears its answer (ADR-0376).
    held: HeldRequest,
}

impl RelayHttpTransport {
    /// Builds a relay transport over `client` for `store_id`, lengthening the client's timeout to
    /// outlast the cloud's park. `held` hears what each pull's answer says of the configuration.
    #[must_use]
    pub fn new(client: CloudHttpClient, store_id: StoreId, held: HeldRequest) -> Self {
        Self {
            client: client.with_timeout(RELAY_REQUEST_TIMEOUT),
            store_id,
            held,
        }
    }

    /// One pull, whatever it says of the configuration.
    async fn pull_once(&self) -> Result<HttpResponse, RelayTransportError> {
        let path = format!("{}?{}", relay_pull_path(self.store_id), self.held.query());
        let response = self
            .client
            .get(&path)
            .await
            .map_err(|error| RelayTransportError::new(error.to_string()))?;
        match response.status {
            200 => Ok(response),
            other => Err(RelayTransportError::new(format!(
                "the cloud refused the order pull with status {other}"
            ))),
        }
    }
}

impl RelayTransport for RelayHttpTransport {
    async fn pull(&self) -> Result<Vec<PendingOrderDto>, RelayTransportError> {
        let response = self
            .pull_once()
            .await
            .inspect_err(|_error| self.held.lost())?;
        self.held.answered(
            response
                .headers
                .iter()
                .find(|(name, _)| name == CONFIG_VERSION_HEADER)
                .map(|(_, value)| value.as_str()),
        );
        serde_json::from_slice::<Vec<PendingOrderDto>>(&response.body).map_err(|error| {
            RelayTransportError::new(format!("the pull response did not parse: {error}"))
        })
    }

    async fn ack(
        &self,
        queued_id: &str,
        outcome: &StoreOutcome,
    ) -> Result<(), RelayTransportError> {
        let path = relay_ack_path(self.store_id, queued_id);
        let body = serde_json::to_vec(outcome).map_err(|error| {
            RelayTransportError::new(format!("the ack body could not be encoded: {error}"))
        })?;
        // Safe to send again: an ack changes only a row that still waits.
        let HttpResponse { status, .. } =
            self.client
                .post(&path, body, Again::AfterABreak)
                .await
                .map_err(|error| RelayTransportError::new(error.to_string()))?;
        match status {
            // The cloud answers 204 whether or not the row was still pending: acking twice is not an
            // error, which is what makes at-least-once redelivery safe.
            204 => Ok(()),
            other => Err(RelayTransportError::new(format!(
                "the cloud refused the order ack with status {other}"
            ))),
        }
    }

    async fn recipient(
        &self,
        subject_id: SubjectId,
    ) -> Result<Option<SubjectRecord>, RelayTransportError> {
        fetch_recipient(&self.client, self.store_id, subject_id).await
    }
}

/// The cloud's answer. Mirrors `pos_cloud::connectors::recipient`'s; no `Debug`, so no value can be
/// printed.
#[derive(Deserialize)]
struct RecipientDto {
    collected_time: i64,
    #[serde(default)]
    retain_until_time: Option<i64>,
    fields: BTreeMap<String, String>,
}

/// The pull route for a store. Pure, so the path the transport builds is checked without a socket.
pub(super) fn relay_pull_path(store_id: StoreId) -> String {
    format!("/sync/stores/{store_id}/orders")
}

/// The ack route for one pulled order. Pure, for the same reason.
pub(super) fn relay_ack_path(store_id: StoreId, queued_id: &str) -> String {
    format!("/sync/stores/{store_id}/orders/{queued_id}/ack")
}

/// The read route for one subject. Pure, so the path is checked without a socket.
fn recipient_path(store_id: StoreId, subject_id: SubjectId) -> String {
    format!("/sync/stores/{store_id}/subjects/{subject_id}")
}

/// Reads one recipient: `Some` on `200`, `None` on `404`, an error otherwise.
pub(super) async fn fetch_recipient(
    client: &CloudHttpClient,
    store_id: StoreId,
    subject_id: SubjectId,
) -> Result<Option<SubjectRecord>, RelayTransportError> {
    let HttpResponse { status, body, .. } = client
        .get(&recipient_path(store_id, subject_id))
        .await
        .map_err(|error| RelayTransportError::new(error.to_string()))?;
    match status {
        200 => record_of(&body).map(Some),
        404 => Ok(None),
        other => Err(RelayTransportError::new(format!(
            "the cloud refused the recipient read with status {other}"
        ))),
    }
}

/// The store's record of an answer: when the cloud kept it and when it expires, as the cloud set.
fn record_of(body: &[u8]) -> Result<SubjectRecord, RelayTransportError> {
    let unreadable = || RelayTransportError::new("the recipient response did not parse");
    let dto: RecipientDto = serde_json::from_slice(body).map_err(|_| unreadable())?;
    let collected_at =
        Timestamp::from_milliseconds_since_epoch(dto.collected_time).map_err(|_| unreadable())?;
    let record = SubjectRecord::new(collected_at, dto.fields);
    Ok(match dto.retain_until_time {
        Some(until) => record.retained_until(
            Timestamp::from_milliseconds_since_epoch(until).map_err(|_| unreadable())?,
        ),
        None => record,
    })
}

/// The answers route for a store. Pure, so the path is checked without a socket.
fn answers_path(store_id: StoreId) -> String {
    format!("/sync/stores/{store_id}/delivery/answers")
}

impl AnswerTransport for RelayHttpTransport {
    async fn post(&self, body: &AnswerBody) -> Result<Posted, RelayTransportError> {
        let bytes = serde_json::to_vec(body)
            .map_err(|_| RelayTransportError::new("the answer could not be encoded"))?;
        // Safe to send again: the cloud gives the vendor the same idempotency key for the same answer.
        let HttpResponse { status, .. } = self
            .client
            .post(&answers_path(self.store_id), bytes, Again::AfterABreak)
            .await
            .map_err(|error| RelayTransportError::new(error.to_string()))?;
        Ok(Posted::of_status(status))
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::{StoreId, SubjectId};
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;

    use super::{recipient_path, record_of};

    #[test]
    fn the_cloud_s_answer_becomes_the_store_s_record_with_its_expiry() {
        let record = record_of(
            br#"{"subject_id":"01J00000000000000000000001","collected_time":1000,"retain_until_time":5000,"fields":{"address":"1 Example Street"}}"#,
        )
        .expect("reads");
        assert_eq!(record.collected_at.as_milliseconds_since_epoch(), 1_000);
        assert_eq!(
            record
                .retain_until
                .map(Timestamp::as_milliseconds_since_epoch),
            Some(5_000)
        );
        assert_eq!(
            record.fields.get("address").map(String::as_str),
            Some("1 Example Street")
        );
        let error = record_of(br#"{"fields":"1 Example Street"}"#).expect_err("refused");
        assert!(
            !error.to_string().contains("Example"),
            "no value in the error"
        );
        assert_eq!(
            recipient_path(
                StoreId::new(Ulid::from_u128(1)),
                SubjectId::new(Ulid::from_u128(2))
            ),
            format!(
                "/sync/stores/{}/subjects/{}",
                StoreId::new(Ulid::from_u128(1)),
                SubjectId::new(Ulid::from_u128(2))
            )
        );
    }
}
