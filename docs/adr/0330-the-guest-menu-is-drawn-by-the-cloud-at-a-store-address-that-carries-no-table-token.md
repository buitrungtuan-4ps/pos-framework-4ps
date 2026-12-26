# ADR-0330 — The guest menu is drawn by the cloud at a store address that carries no table token

**Status** Accepted 2026-12-26 under the owner's decision of 2026-12-26 (render the menu on the
server, after the re-measure crossed ADR-0324 decision 7's trigger) · **Owner**
@maintainers-architecture · **Date** 2026-12-26 · Implements
[ADR-0324](0324-the-guest-page-is-independent-regions-on-a-static-shell.md) decision 7 · Relates to
[ADR-0316](0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md),
[ADR-0322](0322-the-currency-symbol-and-its-position-join-the-published-number-format.md),
[ADR-0327](0327-the-guest-pages-own-files-may-weigh-eighteen-kilobytes-gzip.md),
[ADR-0328](0328-the-guest-menu-answer-names-each-dishs-display-category.md),
[ADR-0283](0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)

## Context

- The re-measure after the region work (#1873, `docs/metrics/guest-2026-12-regions.md`; Slow 4G,
  CPU 4×, 96 dishes, 20 rounds) puts the first dish at **3,722 ms p75** as `pos_cloud` serves it
  and **3,163 ms** behind gzip, against a baseline of 3,126 / 2,844 ms. The trigger is 2.5 s. The
  cause is latency: five request waves of 562.5 ms each (document; style and `app.js`; six modules;
  `money.js`; strings and menu).
- The page's own files are 18,339 B gzip, 93 B under ADR-0327's ceiling of 18,432 B.
- A printed code holds `<origin>/qr/#t=<token>`. Every store shares the address `/qr/`. The token
  `{tenant}.{store}.{table}.{hmac}` is a credential, and it lives in the fragment, which no request
  carries. So the server cannot tell from the request which store's menu to draw, and it must not be
  told the token.
- The menu is not secret (ADR-0324). The JSON answer `GET /v1/qr/menu` does not depend on the table:
  its cache key (`MenuKey`) is store, configuration version, sold-out set, language and minute.
- `pos_cloud` does not compress. The reference deployment's Caddy compresses every site it serves,
  the guest host included (`encode zstd gzip` in `deploy/Caddyfile.d/site.caddy`).

## Options considered

| | Option | For | Against |
|---|---|---|---|
| A | Tune the client: `modulepreload` the modules, import `money.js` from `app.js` | No second renderer | At best three waves, about 2.2 to 2.5 s: at the line, not under it. Not the owner's choice |
| B | Token in the path or query (`/qr/<token>/`) | Codes need no store reference | The credential reaches logs, proxies and history. ADR-0324 decision 5 moved it out of the query for this reason. Rejected |
| C | Short-lived cookie set by a first request carrying the token | Old codes gain too | One more wave before the document, and a new credential in a cookie. Rejected |
| D | **A public menu document at a signed store address; the token stays in the fragment and is used only by the client** | Two waves to the first dish (document, stylesheet); no secret on the wire; one cached document serves every table | New codes are needed for the gain; a second renderer in Rust |
| E | Same as D with bare ids in the path (`/qr/s/{tenant}/{store}/`) | No signature to mint | Anyone can trigger a configuration read with made-up ids, and crawl stores by id |

**D.**

## Decision

1. **A store address.** `GET /qr/s/{store_ref}/`, where `store_ref` is
   `{tenant_id}.{store_id}.{sig}`. `sig` is 32 hex characters: an HMAC-SHA-256 over
   `{tenant_id}.{store_id}`, keyed with a key derived from the table-token secret under the label
   `pos-guest-store-path-v1`. It is verified before any read, under the current secret and then the
   previous one while its overlap runs, as a token is. `sig` grants exactly one thing: reading this
   store's public menu, which any guest can already see. It names no table. New codes hold
   `<origin>/qr/s/{store_ref}/#t=<token>`. `GET /admin/floor/qr` gains an additive `guest_path`
   for the console to print with. The table token stays in the fragment, and the server never sees
   it. Nothing is added to a query string except the existing, non-secret `lang`.
2. **What the cloud draws.** The menu region the client draws today, in the same elements and
   classes: the heading, the search field, the category chips, each category's heading, and each
   orderable dish with its name, its price or "Sold out", and an Add button. The cloud draws from
   the same `GuestMenu` value the JSON answer serialises, and it obeys the same `qr` settings
   (sold-out display, categories). It draws into `guest/index.html`'s `<section id="menu">`, so
   there is no second template. Every catalogue text is HTML-escaped. The page's content security
   policy is unchanged and has no inline script. The cloud draws the menu only when the token read
   would pass the store's guardrails: QR on, store online, within hours. Otherwise, and on a bad
   `sig`, an unknown store, or a store that publishes no `currency_exponent` or `number_format`,
   it serves the plain shell with status `200`. The client then behaves exactly as it does at
   `/qr/` today.
3. **Money is byte-identical to `money.js`.** A Rust formatter in `pos-cloud`'s guest renderer
   works on the integer's decimal digits. It produces exactly `expected` for every vector in
   `packages/shared/format/money-vectors.json`, and a unit test reads that file. The vectors are
   the contract. A change to `money.js` changes the vectors, and so fails the Rust test until both
   agree. This is the second formatter that reads the vectors (after the receipt's). It is not
   extracted to a shared crate, by the third-occurrence rule.
4. **Language, as `guest/app.js` chooses it.** The tag is `lang` when well formed, else the first
   tag of `Accept-Language` (what `navigator.language` is), else the store's display language. The
   menu's names follow the menu answer's rule. The page's words come from the tag's base if it is
   `en`, `vi` or `ja`, else `en`. They are read from the compiled `guest/i18n/*.json`, so every
   string still goes through a key. `<html lang>` says which language was used. Before it is used as
   a cache key, the tag is reduced to one of the menu's languages.
5. **Caching and invalidation.** The rendered document sits beside the built JSON in the per-replica,
   bounded `MenuCache`, under the same `MenuKey` plus the page language. A publish, a sold-out
   change or a sale window's minute therefore makes a new document. The document carries a strong
   `ETag` over its bytes, `Cache-Control: public, no-cache` (no credential is involved, so a shared
   cache may keep it but must revalidate) and `Vary: Accept-Language`. The region carries
   `data-menu-tag`, the `ETag` of the JSON answer built for the same key. Live updates do not
   change: the client keeps reading `/v1/qr/menu` with the token header every `refresh_secs`, with
   ADR-0324 decision 6's backoff. The drawn document is only the first paint.
6. **What the client still does.** It hydrates the drawn region in place and never rebuilds it to
   draw the same thing again. While the document loads, Add buttons are drawn `disabled`, and the
   chips are `#c-…` anchors on both addresses, so they work before any script runs. The menu region
   adopts the drawn rows by `data-menu-item-id` and attaches its handlers. When the token read
   answers with the `ETag` that `data-menu-tag` holds, nothing repaints: counts and the Add buttons
   are set in place. A different answer goes through the existing keyed update. If the token's
   tenant or store differs from the path's, the drawn region is dropped and drawn from the token
   read. The token read still decides everything about the table (refusals, read budget, limits,
   choices, the order). The client still builds only from DOM nodes and never parses markup, so
   ADR-0324 option E stays rejected. `/qr/` with `#t=` keeps the full client path for codes already
   printed.
7. **Compression.** `pos_cloud` adds no compression and no dependency. The front door compresses,
   as the reference Caddy already does for the guest host. The rendered document holds no secret and
   reflects no input except a language from a fixed set, so compressing it exposes nothing.
8. **The target.** On the store address, the first dish at **≤ 2.0 s p75** both as `pos_cloud`
   serves it and behind gzip. The profile, fixture and 20 rounds are as #1873's. The 2.5 s trigger
   stays the line that reopens this record. `ui/perf/guest-first-load.mjs` serves the store route
   with a document the Rust renderer produced from the same 96-dish fixture. The document is
   committed beside the script, and a `pos-cloud` test fails if it drifts. The script also records
   the time until the Add buttons are enabled, and the old address for comparison. Both are
   recorded and neither is gated.
9. **The 18 kB ceiling.** The drawn document is data, not the page's own files. Like the menu
   answer, it has its own budget: for the 96-dish fixture, **at most 40,960 B raw and 6,144 B gzip**
   (best level, as `page.rs` counts), held by a test. ADR-0327's 18,432 B still counts the shell
   and every static file, and it still only falls. The hydration code is paid inside it: the
   pull request that adds it makes room in the page first (the chips as anchors, among others), or
   stops and comes back to the owner.

## Consequences accepted

- **A second menu renderer, in Rust,** held to the client by the money vectors, the shared template
  and an integration test. The client path stays for years, because codes are already printed.
- **Codes already printed are not faster.** A store gets the gain by printing its sheet again. Its
  tokens do not change. A store that never reprints sees no change.
- Routes and fields are added, never changed: one page route and `guest_path` on
  `GET /admin/floor/qr`, with `docs/openapi-admin.json` regenerated. No `pos-proto` type, event,
  permission, setting or protocol version changes, and no dependency is added.
- A public read with no per-table budget. Its cost is bounded by the signature check before any
  read, the bounded cache, and the reduced language key. Anyone holding a code can learn the
  store's ids, as the token already reveals them.
- Implementation lands in separate pull requests: the renderer and route; the client hydration and
  the console's address; the measure. Each carries its docs and, where user-visible, a `changes/`
  file.
