# ADR-0365 — The live link carries a heartbeat

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0018](0018-http-websocket-stack.md) · Relates to
[ADR-0137](0137-a-deep-outbox-warns-and-never-refuses.md), [ADR-0091](0091-durable-edge-auth-state.md)

## Context

A till reconnects its live link when the socket closes, and only then. A path can die without a close: an
access point loses its power, a tablet changes network, the store server's cable is pulled. The browser then
waits for the operating system to give up, which can take minutes, and all that time the status bar reads
"Store connected". A kitchen board only listens, so it shows an old board as a live one and tickets are
missed.

The store server numbers every frame it publishes, and a device that reconnects names its last one and is
sent what it missed. What is missing is only how a till learns that it should reconnect.

## Options considered

| | Option | For and against |
|---|---|---|
| A | **A heartbeat frame on every live link** | Any frame that arrives proves the link, so a slow tablet at full rush is never judged behind. It works whether or not anything is published, and with a lapsed sign-in. It stays right if frames are ever filtered by permission. It costs one small frame per device every few seconds |
| B | `GET /api/sync` says the last sequence, and the till compares | Two more fields. It notices nothing until something is published, or while the read is refused. A till that is only slow looks behind |
| C | WebSocket pings | A browser answers them and never tells the page |

**A.**

## Decision

1. **The store server sends a `heartbeat` frame on every live link every 5 seconds.** It carries no stream
   id and no sequence, names no event and no person, and is not kept for replay.
2. **A till that has received nothing for 10 seconds closes the socket and connects again.** Any frame
   counts. The resume then brings what was missed, or says `resync`.
3. **A heartbeat does not move the till's position.**
4. **A connection attempt is given up after 10 seconds** and tried again on the usual back-off, with a random
   part, so the tills of a store do not all return at the same moment.
5. **When the page becomes visible again or the browser reports it is online, the till checks at once**
   rather than at its next timer. A till that has heard nothing for 10 seconds, because it slept, connects
   again once; the new connection starts its count afresh, so it never loops.

## Configuration

None. The figures are the protocol's, not a store's.

## Consequences accepted

- A dead link is noticed in about 10 seconds, whether or not anything was published.
- A tablet that wakes from sleep connects again even where its old socket would have lived. The resume makes
  that cheap.
- Every device receives twelve small frames a minute while nothing happens.
- A store server and a till are released together, so no till waits for a heartbeat that never comes.
