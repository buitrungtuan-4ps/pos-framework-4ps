// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `/ws` endpoint: one socket per device, fed by the fan-out.
//!
//! A device opens one WebSocket and receives a typed event stream; it never polls
//! ([ADR-0018](../../../../docs/adr/0018-http-websocket-stack.md)). Each socket subscribes to the
//! shared [`Fanout`](crate::fanout::Fanout) and forwards every frame. A device that falls behind is
//! told to reload ([`ServerMessage::Resync`]) rather than being sent stale frames or making the
//! server buffer on its behalf.
//!
//! Every five seconds each socket also carries a `heartbeat`, which is not part of the stream: a path
//! can die without closing the socket, and only a frame that stops arriving tells the device so.
//!
//! # Resuming after a drop
//!
//! A device that reconnects may say where it left off, with the `stream_id` and `sequence` of the
//! last frame it applied: `GET /ws?stream_id=<stream_id>&after_sequence=<sequence>`. The socket then
//! sends every frame after that one before the live stream, or — when the fan-out cannot replay from
//! there ([`Gap`]) — a `resync` first, so the device reloads instead of trusting a hole. The answer
//! is decided once the socket is already subscribed, so a reload it prompts cannot miss a frame
//! published while it runs.
//!
//! Additive: a device that sends neither parameter is served exactly as before, live from the next
//! frame. Anything else that is not a position the fan-out can honour — one parameter without the
//! other, a sequence that is not a number — is a gap, because a device that asked to resume has
//! said it may have missed something, and the safe reading of a request that cannot be understood is
//! that it did.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::rejection::QueryRejection;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use pos_proto::ids::DeviceId;

use crate::fanout::{Frame, Gap, ServerMessage};
use crate::printing::Printers;
use crate::state::AppState;

/// The subprotocol name this endpoint speaks.
///
/// A browser client offers `[SUBPROTOCOL, <device token>]`, because the `WebSocket` API cannot set an
/// `Authorization` header and the token has to reach the gate somehow
/// ([`crate::http::auth::require_paired_device_ws`]). The server selects **this name** and never the
/// token, so the credential does not travel back in the handshake response.
pub(crate) const SUBPROTOCOL: &str = "pos-edge.v1";

/// How often each live link carries a `heartbeat`, published or not, so a device can tell a quiet
/// store from a dead path ([ADR-0365](../../../../docs/adr/0365-the-live-link-carries-a-heartbeat.md)).
/// A device gives the link up after two of them, 10 seconds (`ui/src/api/live.ts`).
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

/// Where a reconnecting device says it left off.
///
/// Both fields are read as text and the sequence is parsed here rather than by the extractor, so a
/// malformed one becomes a [`Gap`] the device can act on instead of a `400` it would reconnect into
/// forever.
#[derive(Debug, Deserialize)]
pub(crate) struct ResumeQuery {
    /// The stream the device's position is on.
    stream_id: Option<String>,
    /// The sequence of the last frame the device applied.
    after_sequence: Option<String>,
}

/// How a socket begins.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// From the next frame, as every device did before resume existed.
    Live,
    /// After a position the device named.
    Resume {
        stream_id: String,
        after_sequence: u64,
    },
    /// The device asked to resume and named nothing the fan-out can honour.
    Unresumable,
}

impl Start {
    fn from_query(query: Result<Query<ResumeQuery>, QueryRejection>) -> Self {
        // `Query` ignores keys it does not name, so a query string with neither of these in it is a
        // device that predates resume, and the only way to fail is to repeat one of them.
        let Ok(Query(query)) = query else {
            return Self::Unresumable;
        };
        match (query.stream_id, query.after_sequence) {
            (None, None) => Self::Live,
            (Some(stream_id), Some(after_sequence)) => match after_sequence.parse() {
                Ok(after_sequence) => Self::Resume {
                    stream_id,
                    after_sequence,
                },
                Err(_) => Self::Unresumable,
            },
            (Some(_), None) | (None, Some(_)) => Self::Unresumable,
        }
    }
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/ws",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the live feed of committed events every device follows"))),
    params(
        ("stream_id" = Option<String>, Query, description = "The stream the device's last applied frame is on, to resume after it"),
        ("after_sequence" = Option<String>, Query, description = "The sequence of that frame. Sent with stream_id or not at all"),
        ("Sec-WebSocket-Protocol" = Option<String>, Header, description = "`pos-edge.v1` and, from a browser, the device token, which cannot travel in Authorization on an upgrade"),
    ),
    responses(
        (status = 101, description = "Upgraded: the device receives the store's live frames, resumed after the named \
                                      position where the fan-out can"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "The request comes from an origin the edge does not permit, or the device \
                                      is bound to a kiosk terminal, which never opens the store's stream"),
        (status = 503, description = "The store has a kiosk terminal and this device's binding cannot be read, \
                                      so whether it is a kiosk is unknown"),
    ),
    tag = "status",
))]
/// Upgrades `GET /ws` to a WebSocket and pumps the fan-out into it.
///
/// Reached only through the paired-device gate: an unpaired host on the store LAN is refused `401`
/// before this runs. Until S0c that gate was absent and this endpoint served the whole
/// committed-event stream — orders, bills, settlements — to anyone who could route to the box.
pub(crate) async fn fan_out(
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    State(state): State<AppState>,
    device: Option<Extension<DeviceId>>,
    printers: Option<Extension<Arc<Printers>>>,
    query: Result<Query<ResumeQuery>, QueryRejection>,
) -> Response {
    // A kiosk sees only its own orders, so never the store's whole stream (ADR-0224 decision 4).
    // A binding that cannot be read on a store with a kiosk is refused too, never guessed at.
    if let (Some(Extension(device)), Some(Extension(printers)), Some(devices)) =
        (device, printers, state.devices.clone())
    {
        match super::kiosk::kiosk_terminal(|| (devices.0)(), &printers, device).await {
            Ok(None) => {}
            Ok(Some(_)) => {
                return (
                    StatusCode::FORBIDDEN,
                    "a kiosk does not open the store's event stream",
                )
                    .into_response();
            }
            Err(_) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "whether this device is a kiosk cannot be read",
                )
                    .into_response();
            }
        }
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let start = Start::from_query(query);
    // Echo the protocol *name* when the client offered it. A client that offered none negotiates
    // none, which RFC 6455 permits and which is what a non-browser consumer authenticating with the
    // `Authorization` header does.
    upgrade
        .protocols([SUBPROTOCOL])
        .on_upgrade(move |socket| pump(socket, state, start))
}

/// Forwards fan-out frames to one device until either side closes, after whatever it missed.
async fn pump(mut socket: WebSocket, state: AppState, start: Start) {
    // Subscribed before anything is sent, on every path, so a frame published while the replay or
    // the resync is on its way is already queued for this socket.
    let (missed, mut feed) = match start {
        Start::Live => (Ok(Vec::new()), state.fanout.subscribe()),
        Start::Resume {
            stream_id,
            after_sequence,
        } => {
            let resumed = state.fanout.resume(&stream_id, after_sequence);
            (resumed.missed, resumed.receiver)
        }
        Start::Unresumable => (Err(Gap), state.fanout.subscribe()),
    };
    let caught_up = match missed {
        Ok(frames) => send_all(&mut socket, &frames).await,
        // The device cannot be told what it missed; tell it to reload instead.
        Err(Gap) => send_resync(&mut socket).await,
    };
    if caught_up.is_err() {
        return; // the device went away mid-replay
    }

    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                if send_own(&mut socket, &ServerMessage::Heartbeat).await.is_err() {
                    break;
                }
            }
            // Server → device: forward each broadcast frame.
            received = feed.recv() => match received {
                Ok(frame) => {
                    if send_frame(&mut socket, &frame).await.is_err() {
                        break; // the device went away
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    // The device fell behind; tell it to reload rather than sending stale frames.
                    if send_resync(&mut socket).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Closed) => break, // the server is shutting down
            },
            // Device → server: nothing is accepted yet. Drain frames so pings are answered (axum
            // auto-pongs) and a close is honoured.
            incoming = socket.recv() => match incoming {
                // The device closed, the stream ended, or it errored — all mean stop.
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                // Any other frame (text, binary, ping) is ignored; axum answers pings itself.
                Some(Ok(_)) => {}
            },
        }
    }
}

/// Sends one fan-out frame.
async fn send_frame(socket: &mut WebSocket, frame: &Frame) -> Result<(), axum::Error> {
    socket.send(Message::Text(frame.as_ref().into())).await
}

/// Sends the frames a reconnecting device missed, oldest first — at most
/// [`REPLAY_CAPACITY`](crate::fanout::REPLAY_CAPACITY) of them.
async fn send_all(socket: &mut WebSocket, frames: &[Frame]) -> Result<(), axum::Error> {
    for frame in frames {
        send_frame(socket, frame).await?;
    }
    Ok(())
}

/// Sends a resync instruction to a device that fell behind, or that cannot be resumed.
async fn send_resync(socket: &mut WebSocket) -> Result<(), axum::Error> {
    send_own(socket, &ServerMessage::Resync).await
}

/// Sends one device a frame of its own, outside the stream, so with no position on it.
async fn send_own(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), axum::Error> {
    // Both messages sent this way are fixed and always serialise; telling the device to reload is
    // the safe answer if one ever did not.
    let json =
        serde_json::to_string(message).unwrap_or_else(|_| "{\"type\":\"resync\"}".to_owned());
    socket.send(Message::Text(json.into())).await
}

#[cfg(test)]
mod tests {
    use axum::extract::Query;

    use super::{ResumeQuery, Start};

    fn query(stream_id: Option<&str>, after_sequence: Option<&str>) -> Start {
        Start::from_query(Ok(Query(ResumeQuery {
            stream_id: stream_id.map(str::to_owned),
            after_sequence: after_sequence.map(str::to_owned),
        })))
    }

    #[test]
    fn a_device_that_names_no_position_is_served_live_as_before() {
        assert_eq!(query(None, None), Start::Live);
    }

    #[test]
    fn a_device_that_names_a_position_resumes_from_it() {
        assert_eq!(
            query(Some("S"), Some("41")),
            Start::Resume {
                stream_id: "S".to_owned(),
                after_sequence: 41
            }
        );
    }

    #[test]
    fn half_a_position_or_an_unreadable_one_is_unresumable() {
        assert_eq!(query(Some("S"), None), Start::Unresumable);
        assert_eq!(query(None, Some("41")), Start::Unresumable);
        assert_eq!(query(Some("S"), Some("forty")), Start::Unresumable);
        assert_eq!(query(Some("S"), Some("-1")), Start::Unresumable);
    }
}
