// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The demo delivery vendor: a sandbox connector with a made-up wire format, so the connector
//! framework is proved end to end without any real marketplace's account, format or data
//! (roadmap-v3 B9.4's sample connector).
//!
//! # Its format
//!
//! The body is JSON:
//!
//! ```json
//! { "order_ref": "D-1001", "placed_at_ms": 1800000000000, "currency": "VND",
//!   "items": [{ "sku": "PIZZA-M", "quantity": 2, "unit_price": 140000, "note": "no basil" }],
//!   "deliver_to": { "name": "…", "phone": "…", "address": "…" } }
//! ```
//!
//! `deliver_to` is optional; when it is there, all three are. `unit_price` is optional, the price
//! the app sold the item at in the currency's minor units, and needs the order's `currency`.
//!
//! and the header `x-demo-signature` is `sha256=` and the lowercase hex HMAC-SHA256 under the
//! connection's `webhook_secret` of:
//!
//! - `<timestamp>.<raw body>`, when the vendor sends `x-demo-timestamp` (Unix seconds). A timestamp
//!   more than [`TIMESTAMP_SKEW_SECS`] from the cloud's clock is refused, so a captured webhook
//!   cannot be replayed later;
//! - the raw body alone, when it does not. This older form is still accepted so no sender breaks,
//!   but only while the order's own signed `placed_at_ms` is within [`BODY_ONLY_WINDOW_MS`] of the
//!   cloud's clock
//!   ([ADR-0283](../../../../docs/adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
//!   decision 4, security finding V2).

use hmac::digest::KeyInit as _;
use hmac::{Hmac, Mac};
use pos_proto::Timestamp;
use pos_proto::money::{CurrencyCode, Money};
use pos_providers::{Family, FieldKind, ProviderDescriptor, SettingField};
use serde::Deserialize;
use sha2::Sha256;

use super::answer::{AnswerCall, AnswerKind, DeliveryAnswer, RejectReason};
use super::{OrderConnector, VendorLine, VendorOrder, VendorRecipient};
use crate::archive::hex_bytes;

/// The connection setting that holds the item map, one `code=menu_item_id` per line.
pub const ITEM_MAP: &str = "item_map";
/// The connection secret the vendor signs its webhooks with.
pub const WEBHOOK_SECRET: &str = "webhook_secret";
/// The header the demo vendor signs in.
pub const SIGNATURE_HEADER: &str = "x-demo-signature";
/// The header the demo vendor sends its signing time in, as Unix seconds.
pub const TIMESTAMP_HEADER: &str = "x-demo-timestamp";
/// How far a signed timestamp may be from the cloud's clock, either way, in seconds.
pub const TIMESTAMP_SKEW_SECS: u64 = 300;
/// How far a body-only signed order's `placed_at_ms` may be from the cloud's clock, either way.
pub const BODY_ONLY_WINDOW_MS: u64 = 24 * 60 * 60 * 1_000;

/// The demo vendor in the cloud's provider catalogue: a sandbox, serving every country.
pub static PROVIDER: ProviderDescriptor = ProviderDescriptor {
    provider_id: "delivery.demo",
    family: Family::Delivery,
    name_key: "provider.delivery.demo",
    countries: &[],
    fields: &[
        SettingField {
            key: ITEM_MAP,
            label_key: "provider.field.item_map",
            kind: FieldKind::Text { max_len: 64_000 },
            required: true,
        },
        SettingField {
            key: super::answer::ANSWER_URL,
            label_key: "provider.field.answer_url",
            kind: FieldKind::Url,
            required: false,
        },
        SettingField {
            key: super::vendors::STAFF_CONFIRM,
            label_key: "provider.field.staff_confirm",
            kind: FieldKind::Flag,
            required: true,
        },
        SettingField {
            key: super::vendors::PREP_MINUTES,
            label_key: "provider.field.prep_minutes",
            kind: FieldKind::Number {
                min: pos_proto::vendors::MIN_PREP_MINUTES as i64,
                max: pos_proto::vendors::MAX_PREP_MINUTES as i64,
            },
            required: true,
        },
        SettingField {
            key: super::vendors::KITCHEN_RELEASE,
            label_key: "provider.field.kitchen_release",
            kind: FieldKind::Choice {
                options: super::vendors::KITCHEN_RELEASE_OPTIONS,
            },
            required: false,
        },
        SettingField {
            key: super::vendors::PRICE_SOURCE,
            label_key: "provider.field.price_source",
            kind: FieldKind::Choice {
                options: super::vendors::PRICE_SOURCE_OPTIONS,
            },
            required: false,
        },
        SettingField {
            key: super::vendors::PRICE_DIFFERENCE_BPS,
            label_key: "provider.field.price_difference_bps",
            kind: FieldKind::Number {
                min: 0,
                max: pos_proto::vendors::MAX_PRICE_DIFFERENCE_BPS as i64,
            },
            required: false,
        },
        SettingField {
            key: super::vendors::PAYMENT,
            label_key: "provider.field.payment",
            kind: FieldKind::Choice {
                options: super::vendors::PAYMENT_OPTIONS,
            },
            required: false,
        },
        SettingField {
            key: super::vendors::PRICE_LIST,
            label_key: "provider.field.price_list",
            kind: FieldKind::Text {
                max_len: pos_proto::menu::MAX_PRICE_LIST_CODE_LEN,
            },
            required: false,
        },
        SettingField {
            key: super::vendors::COMMISSION_BPS,
            label_key: "provider.field.commission_bps",
            kind: FieldKind::Number {
                min: 0,
                max: pos_proto::vendors::MAX_PRICE_DIFFERENCE_BPS as i64,
            },
            required: false,
        },
        SettingField {
            key: WEBHOOK_SECRET,
            label_key: "provider.field.webhook_secret",
            kind: FieldKind::Secret { max_len: 128 },
            required: true,
        },
    ],
    capabilities: &[],
    sandbox: true,
};

/// The demo vendor's connector.
#[derive(Clone, Copy, Debug, Default)]
pub struct DemoConnector;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoOrder {
    order_ref: String,
    placed_at_ms: i64,
    items: Vec<DemoItem>,
    #[serde(default)]
    deliver_to: Option<DemoRecipient>,
    #[serde(default)]
    currency: Option<String>,
}

/// Who the demo vendor's order goes to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoRecipient {
    name: String,
    phone: String,
    address: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DemoItem {
    sku: String,
    quantity: u32,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    unit_price: Option<i64>,
}

impl OrderConnector for DemoConnector {
    fn provider_id(&self) -> &'static str {
        PROVIDER.provider_id
    }

    fn verify(
        &self,
        headers: &axum::http::HeaderMap,
        body: &[u8],
        secret: &str,
        now: Timestamp,
    ) -> bool {
        let Some(signature) = headers
            .get(SIGNATURE_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("sha256="))
            .and_then(hex_bytes)
        else {
            return false;
        };
        let Ok(mut mac) = <Hmac<Sha256>>::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        let now_ms = now.as_milliseconds_since_epoch();
        if let Some(stamp) = headers.get(TIMESTAMP_HEADER) {
            let Some(sent_secs) = stamp
                .to_str()
                .ok()
                .and_then(|text| text.parse::<i64>().ok())
            else {
                return false;
            };
            mac.update(stamp.as_bytes());
            mac.update(b".");
            mac.update(body);
            mac.verify_slice(&signature).is_ok()
                && sent_secs.abs_diff(now_ms / 1_000) <= TIMESTAMP_SKEW_SECS
        } else {
            mac.update(body);
            mac.verify_slice(&signature).is_ok() && placed_recently(body, now_ms)
        }
    }

    fn read(&self, body: &[u8]) -> Result<VendorOrder, &'static str> {
        let order: DemoOrder =
            serde_json::from_slice(body).map_err(|_| "the body is not a demo vendor order")?;
        let currency = order
            .currency
            .as_deref()
            .map(CurrencyCode::parse)
            .transpose()
            .map_err(|_| "the order's currency is not an ISO 4217 code")?;
        let mut lines = Vec::with_capacity(order.items.len());
        for item in order.items {
            let unit_price = match (item.unit_price, currency) {
                (None, _) => None,
                (Some(minor), Some(currency)) if minor >= 0 => Some(Money::new(currency, minor)),
                (Some(_), _) => return Err("a unit price is at least 0, in the order's currency"),
            };
            lines.push(VendorLine {
                item_code: item.sku,
                quantity: item.quantity,
                note: item.note,
                unit_price,
            });
        }
        Ok(VendorOrder {
            reference: order.order_ref,
            placed_at_ms: order.placed_at_ms,
            lines,
            recipient: order.deliver_to.map(|to| VendorRecipient {
                name: to.name,
                phone: to.phone,
                address: to.address,
            }),
        })
    }

    fn answer(&self, reference: &str, answer: &DeliveryAnswer, secret: &str) -> Option<AnswerCall> {
        demo_answer(reference, answer, secret)
    }
}

/// The demo vendor's answer body: `{"order_ref", "answer", "prep_minutes"?, "reason"?}`, the
/// answer in lower case, signed in [`SIGNATURE_HEADER`] as its webhooks are.
fn demo_answer(reference: &str, answer: &DeliveryAnswer, secret: &str) -> Option<AnswerCall> {
    let word = match answer.kind {
        AnswerKind::Accept => "accept",
        AnswerKind::Reject => "reject",
        AnswerKind::Ready => "ready",
        AnswerKind::Busy => "busy",
    };
    let body = serde_json::to_vec(&serde_json::json!({
        "order_ref": reference,
        "answer": word,
        "prep_minutes": answer.prep_minutes,
        "reason": answer.reason.as_ref().map(RejectReason::code),
    }))
    .ok()?;
    let signature = sign(&body, secret)?;
    Some(AnswerCall {
        headers: vec![(SIGNATURE_HEADER.to_owned(), signature)],
        body,
    })
}

/// The one field a body-only signature's freshness is read from.
#[derive(Deserialize)]
struct Placed {
    placed_at_ms: i64,
}

/// Whether a body-only signed order was placed within [`BODY_ONLY_WINDOW_MS`] of `now_ms`. A body
/// that does not say when is not fresh.
fn placed_recently(body: &[u8], now_ms: i64) -> bool {
    serde_json::from_slice::<Placed>(body)
        .is_ok_and(|placed| placed.placed_at_ms.abs_diff(now_ms) <= BODY_ONLY_WINDOW_MS)
}

/// Signs `body` at `timestamp_secs` as the demo vendor does once it sends a timestamp: the value for
/// [`TIMESTAMP_HEADER`] and the value for [`SIGNATURE_HEADER`]. `None` only if HMAC refused the key,
/// which it never does for any length.
#[must_use]
pub fn sign_at(body: &[u8], secret: &str, timestamp_secs: i64) -> Option<(String, String)> {
    let stamp = timestamp_secs.to_string();
    let mut mac = <Hmac<Sha256>>::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(stamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    let signature = format!(
        "sha256={}",
        crate::archive::to_hex(&mac.finalize().into_bytes())
    );
    Some((stamp, signature))
}

/// Signs `body` as the demo vendor does, for tests and a sample request. `None` only if HMAC refused
/// the key, which it never does for any length.
#[must_use]
pub fn sign(body: &[u8], secret: &str) -> Option<String> {
    let mut mac = <Hmac<Sha256>>::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(body);
    Some(format!(
        "sha256={}",
        crate::archive::to_hex(&mac.finalize().into_bytes())
    ))
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};

    use pos_proto::money::{CurrencyCode, Money};

    use pos_proto::Timestamp;

    use super::{
        BODY_ONLY_WINDOW_MS, DemoConnector, PROVIDER, SIGNATURE_HEADER, TIMESTAMP_HEADER,
        TIMESTAMP_SKEW_SECS, sign, sign_at,
    };
    use crate::connectors::OrderConnector as _;

    const BODY: &[u8] = br#"{"order_ref":"D-1001","placed_at_ms":1800000000000,"items":[{"sku":"PIZZA-M","quantity":2,"note":"no basil"}]}"#;

    fn signed(signature: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            SIGNATURE_HEADER,
            HeaderValue::from_str(signature).expect("a header value"),
        );
        headers
    }

    /// The instant [`BODY`] was placed, which the tests take as the cloud's clock.
    fn placed() -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(1_800_000_000_000).expect("an instant")
    }

    fn later(millis: u64) -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(
            1_800_000_000_000 + i64::try_from(millis).expect("small"),
        )
        .expect("an instant")
    }

    #[test]
    fn only_the_vendor_s_own_signature_over_the_exact_body_is_accepted() {
        let connector = DemoConnector;
        let now = placed();
        assert!(connector.verify(
            &signed(&sign(BODY, "demo-secret").expect("signs")),
            BODY,
            "demo-secret",
            now
        ));
        assert!(!connector.verify(
            &signed(&sign(BODY, "other").expect("signs")),
            BODY,
            "demo-secret",
            now
        ));
        assert!(!connector.verify(
            &signed(&sign(b"{}", "demo-secret").expect("signs")),
            BODY,
            "demo-secret",
            now
        ));
        assert!(!connector.verify(&signed("sha256=zz"), BODY, "demo-secret", now));
        assert!(!connector.verify(&HeaderMap::new(), BODY, "demo-secret", now));
    }

    fn stamped(timestamp: &str, signature: &str) -> HeaderMap {
        let mut headers = signed(signature);
        headers.insert(
            TIMESTAMP_HEADER,
            HeaderValue::from_str(timestamp).expect("a header value"),
        );
        headers
    }

    /// ADR-0283 decision 4 (finding V2): a signed timestamp is checked, and a captured webhook is
    /// refused once it is more than [`TIMESTAMP_SKEW_SECS`] old.
    #[test]
    fn a_timestamped_signature_is_accepted_only_near_its_time() {
        let connector = DemoConnector;
        let sent_secs = 1_800_000_000;
        let (stamp, signature) = sign_at(BODY, "demo-secret", sent_secs).expect("signs");
        let headers = stamped(&stamp, &signature);
        assert!(connector.verify(&headers, BODY, "demo-secret", placed()));
        assert!(connector.verify(
            &headers,
            BODY,
            "demo-secret",
            later(TIMESTAMP_SKEW_SECS * 1_000)
        ));
        assert!(
            !connector.verify(
                &headers,
                BODY,
                "demo-secret",
                later((TIMESTAMP_SKEW_SECS + 1) * 1_000)
            ),
            "a replay after the window is refused"
        );
        // The timestamp is under the signature: changing it breaks the signature.
        let moved = stamped(&(sent_secs + 600).to_string(), &signature);
        assert!(!connector.verify(&moved, BODY, "demo-secret", later(600_000)));
        // A body-only signature sent with a timestamp header does not verify.
        let body_only = stamped(&stamp, &sign(BODY, "demo-secret").expect("signs"));
        assert!(!connector.verify(&body_only, BODY, "demo-secret", placed()));
        assert!(!connector.verify(&stamped("soon", &signature), BODY, "demo-secret", placed()));
    }

    /// A body-only signature still verifies, so no sender breaks, but only for an order placed
    /// within [`BODY_ONLY_WINDOW_MS`] of the cloud's clock.
    #[test]
    fn a_body_only_signature_needs_a_recent_order() {
        let connector = DemoConnector;
        let headers = signed(&sign(BODY, "demo-secret").expect("signs"));
        assert!(connector.verify(&headers, BODY, "demo-secret", later(BODY_ONLY_WINDOW_MS)));
        assert!(!connector.verify(
            &headers,
            BODY,
            "demo-secret",
            later(BODY_ONLY_WINDOW_MS + 1)
        ));
        let undated = br#"{"order_ref":"D-1","items":[]}"#;
        assert!(!connector.verify(
            &signed(&sign(undated, "demo-secret").expect("signs")),
            undated,
            "demo-secret",
            placed()
        ));
    }

    #[test]
    fn the_demo_order_reads_into_a_vendor_order() {
        let order = DemoConnector.read(BODY).expect("reads");
        assert_eq!(order.reference, "D-1001");
        assert_eq!(order.lines[0].item_code, "PIZZA-M");
        assert_eq!(order.lines[0].quantity, 2);
        assert!(DemoConnector.read(br#"{"order_ref":"x"}"#).is_err());
        assert!(order.recipient.is_none());
        assert!(
            DemoConnector
                .read(br#"{"order_ref":"x","placed_at_ms":1,"items":[],"address":"1 Street"}"#)
                .is_err(),
            "a field the format does not have is refused"
        );
        assert_eq!(order.lines[0].unit_price, None, "no price quoted");
    }

    /// ADR-0248 decision 1: the app's price for each item rides the line, in the order's currency.
    #[test]
    fn the_demo_order_quotes_the_app_s_price_in_its_currency() {
        let order = DemoConnector
            .read(
                br#"{"order_ref":"D-2","placed_at_ms":1,"currency":"VND",
                    "items":[{"sku":"PIZZA-M","quantity":1,"unit_price":140000}]}"#,
            )
            .expect("reads");
        assert_eq!(
            order.lines[0].unit_price,
            Some(Money::new(CurrencyCode::VND, 140_000))
        );
        for bad in [
            &br#"{"order_ref":"D","placed_at_ms":1,"items":[{"sku":"A","quantity":1,"unit_price":1}]}"#[..],
            br#"{"order_ref":"D","placed_at_ms":1,"currency":"VND","items":[{"sku":"A","quantity":1,"unit_price":-1}]}"#,
            br#"{"order_ref":"D","placed_at_ms":1,"currency":"dong","items":[]}"#,
        ] {
            assert!(DemoConnector.read(bad).is_err());
        }
    }

    #[test]
    fn the_demo_order_names_its_recipient_under_deliver_to() {
        let order = DemoConnector
            .read(
                br#"{"order_ref":"D-1","placed_at_ms":1,"items":[],"deliver_to":{"name":"Test Guest","phone":"000-0000","address":"1 Example Street"}}"#,
            )
            .expect("reads");
        let recipient = order.recipient.expect("a recipient");
        assert_eq!(recipient.address, "1 Example Street");
        assert_eq!(format!("{recipient:?}"), "VendorRecipient([REDACTED])");
        assert!(
            DemoConnector
                .read(br#"{"order_ref":"D-1","placed_at_ms":1,"items":[],"deliver_to":{"address":"x"}}"#)
                .is_err(),
            "a recipient names all three"
        );
    }

    #[test]
    fn the_descriptor_is_a_sandbox_the_catalogue_accepts() {
        assert!(PROVIDER.sandbox);
        pos_providers::Registry::new([&PROVIDER]).expect("a well-formed descriptor");
    }
}
