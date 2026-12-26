# Guest page first load, December 2026, after the region work

**Status** Accepted · **Owner** @maintainers-architecture · **Measured** 2026-12-26

The "after" measurement that
[ADR-0324](../adr/0324-the-guest-page-is-independent-regions-on-a-static-shell.md) decision 7 asks
for: the same script, profile, 96-dish menu and number of rounds as
[the baseline](guest-2026-12-baseline.md), run again now that the page is a static shell with
ES-module regions (ADR-0324, step 5.4) and has its category chips, search and order sheet
(step 5.3, #1869). This file records one moment and is not regenerated.

**Measured at** `3c2958c` on `main` (#1848). The page is `guest/index.html`, `style.css`, seven
modules in `guest/` (`app`, `store`, `ui`, `lang`, `menu`, `cart`, `status`) and `/qr/money.js`
from `packages/shared/format/`, the set `crates/pos-cloud/src/qr_http/page.rs` serves.

## Result

**Both figures are above ADR-0324's trigger of 2.5 s at p75, and later than the baseline.** By
decision 7 the trigger is now read: the first dish is still later than 2.5 s at p75 after the
client work, so the record for a server-rendered, cacheable menu document is due. This pull request
records the figures and changes nothing in the page.

| Figure | Baseline, no compression | **Now, no compression** | Baseline, gzip | **Now, gzip** |
|---|---|---|---|---|
| First dish on screen, p50 | 3,071 ms | **3,652 ms** | 2,803 ms | **3,145 ms** |
| First dish on screen, **p75** | 3,126 ms | **3,722 ms** (+596) | 2,844 ms | **3,163 ms** (+319) |
| First dish on screen, p95 | 3,173 ms | 3,828 ms | 2,919 ms | 3,192 ms |
| Min / max over 20 rounds | 2,937 / 3,196 ms | 3,505 / 3,829 ms | 2,631 / 2,972 ms | 3,104 / 3,205 ms |
| Requests to the first dish | 5, in 4 waves | 12, in 5 waves | 5, in 4 waves | 12, in 5 waves |
| Bytes transferred to the first dish | 75,298 | 96,834 | 15,639 | 26,638 |
| Over the 2.5 s p75 trigger by | 626 ms | **1,222 ms** | 344 ms | **663 ms** |

"Baseline" is "served as `pos_cloud` serves it" and "behind a front door that compresses" in the
baseline's table. A first run of the same 20 rounds on the same machine, discarded only because the
script's reader was then tidied, gave a p75 of 3,759 ms and 3,304 ms: the run-to-run spread is
about 0.1 s, far smaller than the distance to the trigger.

### Weight

| File | Raw bytes | gzip bytes (level 6) | Transferred, no compression | Transferred, gzip |
|---|---|---|---|---|
| `/qr/` (`index.html`) | 516 | 292 | 970 | 770 |
| `/qr/style.css` | 4,484 | 1,571 | 4,938 | 2,049 |
| `/qr/app.js` | 5,807 | 2,316 | 6,268 | 2,801 |
| `/qr/store.js` | 1,261 | 663 | 1,722 | 1,147 |
| `/qr/ui.js` | 7,714 | 3,191 | 8,175 | 3,676 |
| `/qr/lang.js` | 1,085 | 591 | 1,546 | 1,075 |
| `/qr/menu.js` | 8,229 | 3,008 | 8,690 | 3,493 |
| `/qr/cart.js` | 7,136 | 2,755 | 7,597 | 3,240 |
| `/qr/status.js` | 3,878 | 1,549 | 4,339 | 2,034 |
| `/qr/money.js` | 6,137 | 2,308 | 6,598 | 2,793 |
| `/qr/i18n/en.json` | 2,577 | 850 | 3,024 | 1,320 |
| `/qr/i18n/vi.json` | 2,856 | 1,017 | not loaded | not loaded |
| `/qr/i18n/ja.json` | 3,248 | 1,179 | not loaded | not loaded |
| `GET /v1/qr/menu`, 96 dishes, 6 categories | 42,519 | 1,769 | 42,967 | 2,240 |

- **The page's own files** (shell, style and the eight scripts, `money.js` included) are
  **46,247 B raw and 18,339 B gzip** as `page.rs`'s ceiling test counts them (flate2 at its best
  level). That is **93 B under ADR-0327's 18,432 B ceiling**, about half of one percent: almost any
  growth of the page breaks the test. At zlib's default level, the baseline's measure, they are
  18,244 B, against 11,333 B before the region work.
- The menu answer is 5,379 B larger raw than the baseline's: the six `categories` and each dish's
  `display_category_id` (ADR-0328), about 56 B per dish raw and 227 B gzip in all.
- "Transferred" is the browser's own count (`encodedDataLength`): body plus response headers. Each
  response now carries the cloud's whole header set (`Referrer-Policy`, `X-Content-Type-Options`,
  `X-Frame-Options` beside the policy), about 85 B more per response than the baseline's server
  sent, which is about 1 kB of the growth across twelve responses.

## Where the time goes

Read from the import graph, the page now loads in **five** request waves, each paying the 562.5 ms
of added latency at least once: the document; the style and `app.js`; the six modules `app.js`
imports (`cart`, `lang`, `menu`, `status`, `store`, `ui`); `money.js`, which only `ui.js` imports;
then the strings and the menu, read in parallel. The parallel read removed the wave the baseline
predicted (ADR-0324 decision 1), but the module chain added two, so latency alone is about 2.8 s of
each figure, against about 2.25 s before. Without compression, 97 kB at 1.44 Mbit/s and the slowed
CPU account for the rest. Flattening the chain (preloading the modules from the shell, or importing
`money.js` from `app.js`) would win back a wave or two; that is tuning, and is not done here.

## How it was measured, so it can be repeated

- **Script**: [`ui/perf/guest-first-load.mjs`](../../ui/perf/guest-first-load.mjs), run from `ui/`
  exactly as the baseline's:

  ```bash
  POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  POS_GUEST_GZIP=1 POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  ```

  It is a record, not a gate (ADR-0109), and nothing in CI runs it.
- **What it serves** is now read from `crates/pos-cloud/src/qr_http/page.rs`: each route's path,
  the file its `include_str!` compiles in and its content type, so the script serves what the cloud
  serves and cannot drift from it. The run stops before measuring if the reader meets a route it
  does not understand, a script served at a path other than its own name, or a file in `guest/`
  that no route serves. Before this change it served `index.html`, `app.js` and `style.css` only,
  and could not load the page as it is.
- **Fixture**: the baseline's 96 made-up dishes ("Demo dish 01" to "Demo dish 96") in VND, every
  fourth with a group of three toppings and every seventeenth sold out, now in six display
  categories of sixteen ("Demo category 1" to "Demo category 6"), as the menu answer carries them
  since ADR-0328; no person anywhere in it.
- **Profile, rounds and machine**: as the baseline's. Chrome DevTools' Slow 4G (562.5 ms latency,
  180,000 B/s down, 84,375 B/s up), the cache disabled, the CPU slowed 4×, a 390 × 844 mobile
  viewport at 3× in `en-US`; one discarded warm-up round, then 20 rounds, each in a fresh browser
  context; an Intel Xeon @ 2.30 GHz container with 4 cores and 15 GB of memory, headless
  Chromium 159 (Playwright build 1243).
- **Not measured**, as before: TLS, DNS and a real phone. The figures compare one version of the
  page with another on the same profile; they are not a field measurement.
