# ADR-0316 — The guest menu knows what the till ran out of, and is revalidated rather than rebuilt

**Status** Accepted 2026-12-25 under the owner's decision 12 (round 3, item A: "items 86'd at the
till disappear or show sold out on the QR guest menu within seconds"; "all limits are settings") ·
**Owner** @maintainers-architecture · **Date** 2026-12-25 · Extends
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md) decisions 1 and 2 · Relates to
[ADR-0001](0001-offline-first-store-autonomy.md), [ADR-0057](0057-qr-ordering.md),
[ADR-0131](0131-a-chained-event-log.md), [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md)

## Context

- A dish 86'd at the till (`inventory.item.sold_out`, restored by `inventory.item.restored`,
  `pos-edge-app/src/app/orders/sold_out.rs`) is greyed on every till, but `GET /v1/qr/menu` reads
  only the published menu. The guest sees it as orderable and the send is refused
  (`FAILED_PRECONDITION`; the wording was fixed in #1742, the cause was not).
- Both events already travel: they are written in the store's transaction, land in the outbox and
  reach the cloud's one ingest funnel (`Cloud::ingest`, NATS cursor or `POST /internal/ingest`)
  within the publisher's idle interval (5 s) of a connected store. Nothing in the cloud reads them.
- Each menu read loads the store's configuration, deserialises the whole `menu` node and localises
  it. Its answer and the page's five files carry `Cache-Control: no-cache` and **no `ETag`**, so a
  repeat scan downloads about 8 KB gzip again (round-2 audit E4).
- The cloud runs one replica today (ADR-0003, `k8s/` `replicas: 1`), but nothing here may assume it.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. **Project the two existing events into a per-store table at ingest; the menu read applies it** | No new event, no `pos-proto` event or `PROTOCOL_VERSION` change; the events are already the source of truth; works on any number of replicas (PostgreSQL) | A table, a migration, a write per sold-out event |
| B. A new sync message carrying the store's whole sold-out list | Self-healing snapshot | A second path for one fact; a protocol change; duplicates the log |
| C. A new availability config node the edge publishes up | Reuses config plumbing | Config flows cloud→store only (AGENTS.md §1.5); inverting it is a larger decision |
| D. Leave it; better wording only | Nothing to build | The guest still orders what cannot be made |

Option **A**. For the cache: an `ETag` on every guest answer, plus a bounded in-process cache of
built menus, against serving the menu with a `max-age` (stale up to that age, which defeats A).

## Decision

1. **The source is the log.** The cloud projects `inventory.item.sold_out` and
   `inventory.item.restored` into `qr_sold_out` (tenant, store, menu item, whether sold out, and the
   event's ordering key). It is written after the ingest commit, by a seam beside the anchor ledger
   (`SoldOutLedger`), and a failure is logged and never fails ingest, as for anchors (ADR-0131).
   Last writer wins by the event's `chain_seq`, then `event_time`, then `event_id`, so a replayed or
   late batch never undoes a newer mark. No event, payload or protocol version changes.
2. **The menu read applies it.** An item or option the store's till has sold out is
   `available: false` on the guest's wire; an option gains an additive `available` field. What the
   guest then sees is a setting, `qr.sold_out_display`: `SOLD_OUT_DISPLAY_SHOW` (default; listed,
   greyed, "sold out", as a published 86 already is) or `SOLD_OUT_DISPLAY_HIDE` (left out). The
   edge still refuses a sold-out line on send; the menu is a courtesy, the edge is the check.
3. **Freshness without polling cost.** The menu answer carries a strong `ETag` over its body and
   `Cache-Control: private, no-cache`; a matching `If-None-Match` is answered `304` with no body.
   Built menus are kept in a bounded in-process cache keyed by store, published configuration
   version, sold-out set, language and minute (the sale windows), so a read that finds its key
   rebuilds nothing. Its size is `menu_cache_entries` in the `[guest_qr]` table of `cloud.toml`
   (default 1,024); past it the oldest entry goes. Each replica has its own cache, which is correct because the key carries
   everything the body depends on.
4. **The page re-reads.** The answer carries `refresh_secs`, the setting `qr.menu_refresh_secs`
   (default 30; `0` reads only when the page is shown again or a send is refused). The browser's
   cache turns each re-read into a conditional request. A cart line whose dish has run out is marked
   and cannot be sent until removed.
5. **A guest's reads have their own budget.** Menu reads were counted against the order limit
   (`per_table_limit`, 10 a minute by default), which a re-reading page would exhaust. They now
   count against `qr.guest_reads_per_window` (default 120) in the same `rate_window_secs`. Whether that
   counter is shared across replicas is decided with the guest's order status, in the ADR that
   follows this one.
6. **The page's files** carry an `ETag` computed once from their compiled bytes and keep
   `no-cache`, so a repeat scan costs five `304`s.
7. **Where the values live.** The three `qr.*` values are register settings (ADR-0160), at every
   scope the register has (tenant, brand, store group, store); the cloud applies them, so every
   release honours them. A country that needs another default sets it in its country pack's
   recommended settings; the register has no per-country scope and this ADR does not add one.

## Consequences accepted

- Offline: a store that cannot publish leaves the cloud's set as it last heard it (ADR-0001); the
  edge's refusal on send remains the backstop, and the page already words it (#1742).
- A new table and migration; one conditional upsert per sold-out or restore event; one indexed read
  per menu read. The menu answer gains `refresh_secs` and an option's `available`: additive.
- An upgrade changes a default: menu reads stop sharing the order budget (upgrade note).
- `pos-proto` gains three optional fields on the `qr` node and the `SoldOutDisplay` enum (a config
  node, not an event or the protocol); the settings snapshot and `configuration.md` grow.
