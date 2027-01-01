# ADR-0386 — A store keeps one connection to the cloud, over HTTP/2, and compresses what it sends

**Status** Accepted 2026-12-31 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-31 · Extends
[ADR-0054](0054-edge-cloud-http-client.md), [ADR-0062](0062-the-relay-wake.md) and
[ADR-0143](0143-the-device-credential-syncs-and-events-travel-over-https.md) · Trust, certificates and TLS
versions stay as ADR-0054 and [ADR-0090](0090-tls-postures.md) set them

## Context

A store holds an order request open, sends events every 5 s, and asks for its configuration and reports its
health every 30 s. Each request opens its own TCP and TLS connection over HTTP/1.1, and nothing the store
sends or receives is compressed: it never says that it accepts gzip, so Caddy's `encode` does nothing.

Measured with today's client and a prototype, through Caddy 2.10.0, over a made-up line (a tunnel that
delays and drops real packets; the cloud is a stand-in that answers in the same shapes):

| | Today | Kept, HTTP/2 | Kept, HTTP/1.1 |
|---|---|---|---|
| A batch of 10 events, 40 ms round trip: p50 / p95 | 166 / 173 ms | 42 / 46 ms | 42 / 47 ms |
| The same, 80 ms and 1% loss, 200 batches | 324 / 613 ms | 124 / 207 ms | 102 / 126 ms |
| The same, 200 ms and 3% loss | 807 / 1,820 ms | 203 / 854 ms | 203 / 883 ms |
| The whole configuration of 300 dishes (743 kB), 80 ms and 1% loss: p50 | 981 ms | 193 ms | 181 ms |
| One trading store: sent / received a minute | 99 / 22 kB | 28 / 6 kB | 30 / 7 kB |
| New connections a minute | 18.5 | 0.5 | 2 |
| 1,000 stores for a minute: Caddy's processor time / memory | 13.8 s / 177 MB | 8.4 s / 205 MB | 7.9 s / 274 MB |
| The line forgets every open connection: longest time with no batch accepted | 0.8 s | 10.6 s | 16.3 s |

A kept connection is worse in one row, the last: a request already sent on a dead connection waits until
the death is noticed, where a new connection would have been opened anyway. The other runs had 60 batches, so
their p95 on a lossy line is rough. Decision 5's second try is for that row; it was not in the prototype. The processor and memory row was taken with a ping every 10 s, not 5.

A cloud that answers every batch in 4 s, 1,000 stores for 40 s: 7,992 batches reach it with no second try,
8,992 with decision 5's rule, and 15,980 if every batch were sent again after 3 s, for 5.3, 6.1 and 13.3 s of
Caddy's processor time.

## Options considered

| | Option | For | Against |
|---|---|---|---|
| A | A connection per request, compressed | No state to go wrong | Three round trips before each request; most of the cost stays |
| B | Keep a few HTTP/1.1 connections | No new dependency; as fast as C | Cannot be asked whether it is alive: a connection that died in silence is found only by a request that runs out of time. Two to four connections for each store |
| C | **HTTP/2, falling back to B where the far side does not speak it** | One connection, requests side by side, and a ping that finds a dead one | The `h2` crate; one lost packet holds up every request on the connection |
| D | HTTP/3 | No request waits for another's lost packet | See below |

**C.** Speed alone would not choose it over B, which is as fast or a little faster. The dead connection does: a sale is to be sent at once, and a
cell of several servers needs a store to leave a dead one by itself.

**HTTP/3 is not wanted here.** Its gain is on many downloads side by side over a lossy line, and a store sends one
small batch at a time. It needs UDP 443 open in every shop's router and firewall, a second TLS and transport
stack in the store's binary, and a fallback to HTTP/2 that would still have to be right.

## Decision

1. **One shared piece.** `CloudConnection` in `cloud-sync-http` holds the connection; both clients send
   through it, and every loop of a store shares one. The credential travels with each request, as today.
2. **HTTP/2 where the cloud offers it, else HTTP/1.1** with at most four unused connections kept. The TLS
   client configuration gains one line and nothing else: `alpn_protocols = ["h2", "http/1.1"]`.
3. **A silent connection is noticed within 10 s.** After 5 s without a frame the cloud is pinged; with no
   answer in 5 s the connection is given up, and every request on it fails at once. A request that runs out
   of its own time (15 s; 30 s for the order request) also gives its connection up. Over HTTP/1.1 only the
   second holds.
4. **The cloud's name may have several addresses.** Every new connection resolves the name again, so no
   address is kept for ever. The addresses are tried in turn: at once after a refusal, after 4 s for one that
   is silent, its TLS handshake included. The server whose connection was given up last is tried last. The
   request's own time limit covers all of it.
   A ping is answered by the proxy, which may live in front of a cloud that does not. So three answers in a
   row of 502, 503 or 504 also give the connection up, and the next address is tried. Only answers without
   the cloud's own error body count: where the cloud itself refuses, another server is no better. This
   applies only while the name has more than one address, and never twice within a pause that starts at 5 s
   and doubles to 5 minutes; an answer from the cloud sets it back.
5. **What may be sent again.** A request that never left is sent on a new connection, whatever it is. One that
   broke on a kept connection is sent once more only where the table below says so. **An event batch with no
   answer after 3 s is also sent on a new connection, once**, and the first answer counts. No other request
   does that. It is done only if the batch before it was answered within 3 s, so a cloud that is merely slow
   gets one more batch from each store and not twice the load. A second try with no answer either fails, and
   the event loop goes back to its own pauses.
6. **Compression is gzip, both ways.** The store accepts it and Caddy's `encode` does the rest. A JSON body
   of 1 kB or more is sent compressed, which in practice is the events. The cloud unpacks on the events route
   only, and its 4 MiB limit counts the unpacked bytes. The store stops unpacking at a limit stated for each
   route, while unpacking and not after, and an answer that passes it has failed. An archive or an update is
   not compressed again. No zstd: it would add a C library for a few percent.
   **A body that carries a secret carries nothing a guest or a vendor can choose**: the size of a compressed
   body tells something of what is in it. The credential header is marked as sensitive, so HTTP/2's own header
   compression never keeps it.
7. **Reconnecting needs no spreading of its own.** Requests that start together open one connection. A
   thousand stores that connected in the same instant were all served within 2 s, for 1.1 s of Caddy's
   processor time; today's stores open as many every 3 s. The loops keep their own pauses after a failure.

| Request | Sent again after a broken connection? | Why it is safe, or not |
|---|---|---|
| Event batch | Yes, and after 3 s of silence | The cloud stores an event once, by its id |
| Configuration, translations and other reads | Yes | They change nothing |
| Order pull | Yes | A repeat returns the same waiting rows; a row handed twice makes one order (ADR-0348 decision 4) |
| Order acknowledgement | Yes | It changes only a row that still waits |
| Delivery answer | Yes | It carries the same `Idempotency-Key` |
| Heartbeat | No | The next one says more |
| Everything else | No | Its own loop, or the person asking, decides |

| What happens | What the store does |
|---|---|
| The shop's address or line changes | The old connection is dead in silence: 3 s for an event batch, 10 s at most for the rest, then a new one |
| A proxy in between speaks only HTTP/1.1 | The handshake agrees on HTTP/1.1. One that opens TLS is refused, as today |
| A router forgets quiet connections | The ping keeps it known; the held order request does not have to |
| The cloud restarts | It closes the connection or says that it will; the next request opens a new one |
| A long outage | Each loop retries at its own pace, one dial at a time; the outbox holds and the counter sells |

## Dependencies

`h2` 0.4 (MIT, by hyper's own authors), through hyper's `http2` feature, the one crate
new to the lock file. It parses what the cloud sends, inside TLS, so only a trusted cloud reaches it. `flate2` and
tower-http's gzip are in the lock file already.

## Consequences accepted

- Every store holds one connection and one stream open at Caddy: about 0.2 MB of memory each.
- One lost packet delays every request on the connection by one retransmission.
- An operator who counts connections sees stores as few and long, not many and short.
- Where no proxy compresses in front of the cloud, answers travel as they are; requests are compressed.

## Amendment 1 — 2027-01-01: the pause between two moves ends at one minute

Decision 4's pause doubles to 1 minute, not 5, and has a random part, so a fleet does not move in step. It holds
back the next move, never a request. After five minutes a store could still be on a dead server although the
other had long been back, and one move a minute from each store costs next to nothing.
