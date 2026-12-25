# ADR-0317 — A guest follows their order on a bounded stream, and the table limit can be shared

**Status** Accepted 2026-12-25 under the owner's decision 12 (round 3, item B: "guest order status
after sending … via a bounded server-sent-events stream … with configurable limits … falls back
gracefully"; "the per-table rate limit … correct with more than one cloud replica") · **Owner**
@maintainers-architecture · **Date** 2026-12-25 · Extends
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 2 and
[ADR-0057](0057-qr-ordering.md) (the per-table limit) · Relates to
[ADR-0061](0061-order-relay.md), [ADR-0062](0062-the-relay-wake.md),
[ADR-0116](0116-the-qr-hold-is-derived-and-it-gates-firing.md),
[ADR-0247](0247-a-guest-or-vendor-order-reaches-the-kitchen-as-the-store-chooses.md),
[ADR-0282](0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md),
[ADR-0293](0293-each-api-key-has-its-own-rate-limit-under-its-tenants.md),
[ADR-0316](0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)

## Context

- After "Send order" the page says "staff will confirm shortly" and nothing more. The guest calls a
  server over to ask whether it went through, and a refusal is never seen.
- What the guest needs is already recorded, in two places. The relay's queue row
  (`order_queue`, ADR-0061) says whether the store has taken the order, and the store's acceptance
  or refusal with its class. The store's log says what staff did next: `sales.order.opened`
  (channel `QR`, a table), `sales.order.confirmed_by_staff`, `sales.order.rejected_by_staff` with
  its reason code (ADR-0116), `sales.table.merged` when a guest's lines join the table's order, and
  `sales.order_line.fired` when the kitchen gets it (ADR-0247). The store ships its log in order.
- The per-table limit (`TableRateLimiter`) is per process. With N replicas behind a balancer a
  table gets N times its budget. The cloud is one replica today (ADR-0003; ADR-0293 decision 5
  keeps the API-key limiter in process for that reason), so the fix must be a deployment choice.
- 1,000 stores with a few phones each must not become unbounded connections or queries.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. **One read of the stage, offered as a JSON read and as a bounded server-sent-events stream; the page falls back to the read** | One derivation; a stream costs one connection and a re-read per interval; a phone without `EventSource`, or over a bound, still learns | A projection table, two routes, four settings |
| B. Polling only | Simplest | Each phone pays a request per interval for minutes; slower to show a change |
| C. WebSocket | Two-way | Nothing to send up; heavier through proxies; no browser fallback built in |
| D. Push from the edge to the phone | Lowest latency | The store is outbound-only (AGENTS.md §1.3) and the phone is not on its LAN |

Option **A**. For the limit: a PostgreSQL counter as a `cloud.toml` choice, against NATS KV (a new
infrastructure dependency) or sticky routing (a balancer feature every deployment would need).

## Decision

1. **Four stages, one derivation.** `GUEST_ORDER_STAGE_RECEIVED` (the cloud holds it; the store has
   not taken it, or staff have not yet confirmed it where the store asks for that),
   `GUEST_ORDER_STAGE_ACCEPTED` (confirmed, or accepted by a store that does not confirm),
   `GUEST_ORDER_STAGE_SENT_TO_KITCHEN` (a line of it fired), and `GUEST_ORDER_STAGE_REFUSED` (the
   store refused it at intake, or staff rejected it). Derived on each read from the relay row for
   the token's table and the guest's reference (the same table-prefixed key as the send, so no other
   table's order can be named) and from the progress row of the order it became.
2. **The progress row.** `qr_order_progress` (tenant, store, order, confirmed, refused with reason
   code, sent, the order it joined) is written after the ingest commit by a seam beside the anchor
   ledger, and never fails ingest: `sales.order.opened` on the `QR` channel with a table creates
   it; the four later events update it, and a fire on the order it joined after the join counts as
   sent. Nothing is written for any other order. Rows go with the operational records sweep after
   `operational_retention_days` (ADR-0282). No event, payload or protocol version changes.
3. **The reason.** A staff rejection shows the reason code's name in the guest's language from the
   store's published list, where `qr.status_shows_reason` is on (default on); off, or for an intake
   refusal, the page words the refusal class itself. No person, note or staff name is ever sent.
4. **Two routes.** `GET /v1/qr/order_status?table_token=…&reference=…&lang=…` answers the stage once.
   `GET /v1/qr/order_status/stream` with the same query answers `text/event-stream`: a `status`
   event now and at each change, a keep-alive comment between, and the end of the stream at a final
   stage (sent or refused), or after `qr.status_stream_idle_secs` (default 300) with no change. The
   server re-reads every `qr.status_poll_secs` (default 5); a cross-process wake (ADR-0062) is not
   needed for a latency of seconds. Both routes check the token, the switch and the guest read
   budget (ADR-0316 decision 5); opening a stream counts once.
5. **Bounds.** Each replica holds at most `qr.status_streams_per_store` streams for one store
   (default 50) and `status_streams_max` in all (the `[guest_qr]` table of `cloud.toml`, default
   2,000). Past either, the
   stream route answers `429` with `retry_secs`, and the page reads the JSON route every
   `qr.status_poll_secs` instead, as it does when `EventSource` is missing or the stream drops.
   The per-store bound is per replica, and says so in `docs/configuration.md`: a crashed replica's
   streams cannot hold a shared count, and the process bound is what protects a replica.
6. **The table limit can be shared.** `table_limit` in the `[guest_qr]` table of `cloud.toml`:
   `process` (default; the
   exact sliding window in memory, correct for one replica) or `shared` (one PostgreSQL row per
   store, table and budget holding the previous and current window's counts, the sliding-window
   estimate; correct for any number of replicas, at one read and one upsert per counted request).
   Every deployment with more than one replica must set `shared`; the deployment guide says so.
   Rows stay bounded by the tables printed: two per table. Both choices fail open: a counter that
   cannot be read counts nothing, as a restart already does.
7. **The page.** After a send the page opens the stream for that reference, shows the stage in
   words (en, vi, ja), keeps it after a reload (the reference is already in `sessionStorage`), and
   falls back as decision 5 says. Nothing new is asked of the guest.

## Consequences accepted

- Two public read routes on the guest origin; their shapes are internal to the guest page, as
  `/v1/qr/menu`'s are, and are additive.
- A new table and migration for progress; another for the shared limit. Per open stream, one
  indexed read per `qr.status_poll_secs`: at the defaults, 50 streams × 1,000 stores is at most
  10,000 reads a second fleet-wide, bounded by the settings rather than by guests.
- "Sent" is the first fire of the order, or of the table's order after the guest's lines joined it;
  a fire of the table's other lines after the join reads as sent too. Accepted: the table's lines
  normally fire together.
- `pos-proto` gains four optional fields on the `qr` node, register settings the cloud applies
  (so every release honours them); no event or protocol change. `cloud.toml` gains two keys with
  defaults. A country needing other values sets them in its pack's recommended settings, as
  ADR-0316 decision 7 says.
