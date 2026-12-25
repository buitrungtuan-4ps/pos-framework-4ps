# ADR-0324 — The guest page is independent regions on a static shell, and a server-rendered menu waits for a number

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal v2 (decisions
D-8 and D-14b; the trigger figure, 2.5 s at p75 on Slow 4G, is the owner's) · **Owner**
@maintainers-architecture · **Date** 2026-12-25 · Builds on
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md),
[ADR-0283](0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md),
[ADR-0316](0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md),
[ADR-0317](0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md),
[ADR-0319](0319-an-open-guest-menu-re-reads-every-ten-seconds-by-default.md) · Relates to
[ADR-0136](0136-a-store-publishes-how-it-writes-numbers.md)

## Context

The guest page (`guest/app.js`, 541 lines, about 7.5 kB gzip with its HTML and CSS) is a static
shell served with an `ETag` (ADR-0316 decision 6). It draws every screen from DOM nodes. The review
of the page against `main` found five gaps:

- **The whole page is rebuilt on every tap.** `render()` replaces the document, so the menu list
  loses its scroll and the cart count changes with no visible cue.
- **Limits are restated.** `MAX_LINES = 30` and `MAX_QUANTITY = 20` are written in `app.js`. The
  cloud enforces 30 lines (`MAX_GUEST_LINES` in `qr_http.rs`) and has no quantity bound of its own.
- **Money is divided as a float.** `price()` passes `amount_minor / 10 ** digits` to
  `Intl.NumberFormat`. Decimals come from the browser's currency data, not the store's published
  format (ADR-0136). `groupPrice()` rounds a mean with `Math.ceil(sum / n)`.
- **The table token is in the query string** of `/v1/qr/menu` and `/v1/qr/order_status`. A query
  string reaches proxy logs, front-door redirects and browser history. The token is a credential.
- **Re-reads have no backoff.** ADR-0316 and PR #1790 made re-reads conditional (`304`), every
  `refresh_secs` while the page is visible, and again when the page is shown. A failure is ignored
  and retried at the same pace. A guest whose network dropped is not told the menu may be stale.

Islands Architecture in its real sense means a mostly static server-rendered document with small
regions hydrated on their own. It is a real option for this page and for no other surface. The menu
is not secret, and the cloud could render a public menu document per store and language. That
would show the first content in one request wave instead of today's four. Its costs are a second
renderer of the menu in Rust, two paths that live for years (codes already printed keep the client
path), and a cache that must guard what the per-table read limit guards today.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the page as it is | The five gaps above |
| B | **Independent regions on the static shell, framework-free, within 15 kB gzip; server-rendered menu deferred behind a measured trigger** | Hand-written keyed updates; a second look later if the number says so |
| C | Rewrite the page in Solid, as the till | A framework and a build step for one stateless menu and one cart; the weight roughly triples |
| D | Server-rendered menu document now, with cart and status as islands | A second renderer and two paths for years, before any measurement says first load is too slow |
| E | HTML fragments fetched and injected by script | Breaks the page's "builds nothing from markup" property and does not gain the first paint |

**B.** E is rejected outright, not deferred.

## Decision

1. **Independent regions.** The page is a static shell with four regions: language bar, menu, cart
   bar and sheet, and order status. Each region is an ES module. Each owns its data, its loading,
   empty and error states, and its failure, and repaints only when its own data changed. A small
   store (under 50 lines) holds the menu, the cart and the status. Updates are keyed: tapping a dish
   changes that dish's count and the cart bar, never the whole document. The menu region does not
   repaint on a `304`. Strings and the menu are requested in parallel. No framework, no build step
   and no service worker. Everything is still built from DOM nodes and `textContent`, and the
   existing test that pins this stays.
2. **A weight ceiling of 15 kB gzip** for the page's own files (HTML, scripts, styles), gated in CI.
   One language's strings and the menu answer have budgets of their own. The page moves to a
   framework only through a new record, when it gains a third stateful flow beyond ordering and
   following an order, or passes 1,200 lines.
3. **Limits and number format come in the menu answer.** `GET /v1/qr/menu` gains three fields:
   - `limits`: `max_lines` (the cloud's `MAX_GUEST_LINES`, 30) and `max_line_quantity`. The intake
     gains `max_line_quantity` as a constant beside `MAX_GUEST_LINES`, set to 20, today's page value,
     and refuses a line above it as it refuses too many lines. No order the page can send today is
     refused.
   - `number_format`: the store's published format, the same object the `locale` node publishes
     (ADR-0136). A field added to that object later reaches the page with no change to this route.
   - `currency_exponent`: the currency's number of decimals, as published.

   These are input bounds and published facts, not store preferences, so no setting is added. The
   page restates none of them. An older page ignores the new fields.
4. **No float arithmetic on money.** The page formats integer minor units by working on the
   integer's decimal digits: it splits them at `currency_exponent` and groups them with the
   published separators. It never divides an amount. It uses the integer formatter and test vectors
   the till shares. A mean rounded up is an integer ceiling division (quotient, plus one when there
   is a remainder). The page's totals stay estimates. The store prices the order.
5. **The table token moves to a header.** The page sends the token in the request header
   `pos-table-token` on `GET /v1/qr/menu` and `GET /v1/qr/order_status`. The order body already
   carries it. The cloud reads the header first and the query second. The query form stays
   accepted, because routes are additive and an open tab of an older page still uses it. It is
   deprecated in the OpenAPI document. A token-bearing answer carries `Vary: pos-table-token`, and
   its `ETag` covers the store's build (ADR-0316 decision 3 already keys it so). One browser
   reading two stores' menus at the same URL therefore never reuses the wrong one. The status
   stream (`/v1/qr/order_status/stream`) keeps the query, because `EventSource` cannot send a
   header. The cloud never writes a `/v1/qr/*` query string to its logs. The header joins the table
   in `docs/naming-and-api.md` with the code.
6. **Re-reads follow `refresh_secs`, as conditional requests, with backoff.** While the page is
   visible, the menu is re-read every `refresh_secs`. The browser makes the read conditional from
   the `ETag`, and an unchanged menu costs a `304`.
   - **Backoff.** After the n-th consecutive failure (no answer, `5xx` or `429`) the next re-read
     waits `refresh_secs × 2ⁿ`, capped at 120 s, with ±10% jitter so a fleet does not return in step
     after an outage. A `Retry-After` on a `429` is honoured. One success returns to `refresh_secs`.
   - **Stale notice.** After three consecutive failures the menu region shows "the menu may be out
     of date", through a translation key, until the next success. Sending stays possible: the store
     checks the order.
   - **Visible.** A re-read fires at once when the page becomes visible again, whatever the backoff.
   - **Off.** `refresh_secs = 0` keeps ADR-0316's meaning: no timer, only the re-reads on becoming
     visible and after a refused send.
7. **A server-rendered static menu is deferred, with a trigger the owner set.** First load is
   measured on a throttled Slow 4G profile with the 96-dish fixture: time to the first dish on
   screen, and total weight. It is measured once before the region work and again after it, and
   both results are recorded under `docs/metrics/`. If the first dish is still later than **2.5 s at
   p75** after the client work, a new record is written for a public, cacheable menu document per
   store and language, with cart and status as islands. Until then, nothing is built toward it.

## Consequences accepted

- Cloud changes are additive: three optional fields in the menu answer, one request header, and a
  `Vary`. One input bound becomes enforced at the intake, at the value the page already used. No
  `pos-proto`, event, permission or protocol-version change.
- The page keeps hand-written DOM code. Keyed updates cost more care than replacing the document.
  The weight gate and the guest replay hold the line.
- The query form of the token stays accepted for as long as routes are additive. The stream keeps
  it, so the token can still appear in a stream URL. The log rule covers that.
- A guest on a failing network sees a stale notice and slower retries instead of silent retries at
  full pace.
- The trigger is a number, not a judgement. If it is crossed, the cost of a second renderer is
  accepted then, in its own record.
