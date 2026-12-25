# ADR-0319 — An open guest menu re-reads every ten seconds by default

**Status** Accepted 2026-12-25 under the owner's decision of 2026-12-25 (the QR guest menu's default
refresh goes from 30 s to 10 s; the bounds stay) · **Owner** @maintainers-architecture · **Date**
2026-12-25 · Amends [ADR-0316](0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
decision 4 (the default only) · Relates to [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md)

## Context

- ADR-0316 decision 4 set `qr.menu_refresh_secs`, how often an open guest page re-reads its menu, to
  `30` by default (`0` to `3600`; `0` reads only when the page is shown again or a send is refused).
  The owner's aim for that ADR was that a dish 86'd at the till changes on the guest menu "within
  seconds".
- A sold-out mark reaches the cloud within the publisher's idle interval (5 s) of a connected store.
  The guest then sees it at the page's next read, so the worst-case delay is about 5 s plus the
  refresh interval, and the average about 2.5 s plus half of it.
- A re-read of an unchanged menu is a conditional request answered `304` with no body (ADR-0316
  decision 3). Each still costs the cloud a token check, an effective-configuration lookup and one
  indexed sold-out read, and counts against the table's `qr.guest_reads_per_window` (120 per 60 s
  rate window by default).
- Load is estimated with the capacity model's scenario B (1,000 stores, ~4,200 concurrent QR
  sessions at peak, [`capacity-and-reliability.md`](../capacity-and-reliability.md) §2), and with three
  times that as a pessimistic case (every phone at a table open).

## Options considered

| Default | Guest staleness (worst / average) | Re-reads at peak, 1,000 stores (scenario B / ×3) | Reads per phone per minute (phones per table before 120 runs out) | Pros | Cons |
|---|---|---|---|---|---|
| **30 s** (ADR-0316) | ~35 s / ~17.5 s | ~140/s / ~420/s | 2 (60) | Least load; most headroom in the read budget | Not "within seconds": a guest can order a dish that ran out half a minute ago and be refused on send |
| **10 s** | ~15 s / ~7.5 s | ~420/s / ~1,260/s | 6 (20) | Meets "within seconds" for most guests; at ~0.3 KB per `304`, about 1 Mbit/s at scenario B's peak; a party of up to 20 phones stays inside the read budget | Three times the requests of 30 s: about 420 indexed reads a second at scenario B's peak |
| **5 s** | ~10 s / ~5 s | ~840/s / ~2,520/s | 12 (10) | Freshest; staleness is then dominated by the publisher's own 5 s | Six times the requests of 30 s for ~2.5 s less average staleness than 10 s; a table of 10 or more phones can spend its whole read budget on refreshes and be refused a read |

## Decision

1. **The default of `qr.menu_refresh_secs` is `10`.** The bounds (`0` to `3600`), the `0` meaning,
   the scopes (tenant, brand, store group, store) and everything else in ADR-0316 stay as decided.
2. A store, brand or tenant that wants less load or a longer interval sets the setting, as before; a
   country pack may recommend another value.

## Consequences accepted

- An upgrade changes a default: a store that never set the value re-reads three times as often
  (upgrade note). A store that set it keeps its value.
- About 420 conditional reads a second at scenario B's peak (~1,260 in the pessimistic case), each
  a `304` with no body once ADR-0316 decision 3's `ETag` ships. Until it ships, every read rebuilds
  and sends the whole menu (about 8 KB gzip, ~3.4 MB/s at scenario B's peak), so the cheap re-read
  this decision assumes depends on that work landing first.
- The read budget's headroom falls from 60 phones per table to 20; `qr.guest_reads_per_window` is the
  setting to raise for a store with very large tables.
- The settings snapshot's `default=` and [`configuration.md`](../configuration.md) change with the
  code; the wire, the OpenAPI documents, events and permissions do not.
