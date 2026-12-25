# Guest page first load, December 2026 baseline

**Status** Accepted · **Owner** @maintainers-architecture · **Measured** 2026-12-25

The "before" measurement that
[ADR-0324](../adr/0324-the-guest-page-is-independent-regions-on-a-static-shell.md) decision 7 asks
for: the time to the first dish on screen and the page's total weight, on a throttled Slow 4G
profile with a 96-dish menu, taken **before** the region work (step 5.4 of the UI standard
proposal). The same script is run again after that work, and the result goes in a file beside this
one. This file records one moment and is not regenerated.

**Measured at** `7dd2f93` on `main` (#1841). The page is `guest/app.js` at 677 lines, one redraw
function, with integer money and the token in a header (#1819) and re-read backoff (#1820).

## Result

| Figure | Served as `pos_cloud` serves it (no compression) | Behind a front door that compresses (gzip) |
|---|---|---|
| First dish on screen, p50 | 3,071 ms | 2,803 ms |
| First dish on screen, **p75** | **3,126 ms** | **2,844 ms** |
| First dish on screen, p95 | 3,173 ms | 2,919 ms |
| Min / max over 20 rounds | 2,937 / 3,196 ms | 2,631 / 2,972 ms |
| Requests to the first dish | 5, in 4 waves | 5, in 4 waves |
| Bytes transferred to the first dish | 75,298 | 15,639 |

**Both figures are above ADR-0324's trigger of 2.5 s at p75.** The trigger is read after the
client-region work, not now: this is the number that work is measured against.

### Weight

| File | Raw bytes | gzip bytes | Transferred, no compression | Transferred, gzip |
|---|---|---|---|---|
| `/qr/` (`index.html`) | 329 | 221 | 697 | 613 |
| `/qr/app.js` | 30,452 | 9,917 | 30,828 | 10,316 |
| `/qr/style.css` | 3,113 | 1,195 | 3,481 | 1,587 |
| `/qr/i18n/en.json` | 2,429 | 812 | 2,790 | 1,196 |
| `/qr/i18n/vi.json` | 2,703 | 970 | not loaded | not loaded |
| `/qr/i18n/ja.json` | 3,084 | 1,129 | not loaded | not loaded |
| `GET /v1/qr/menu`, 96 dishes | 37,140 | 1,542 | 37,502 | 1,927 |

- **The page's own files** (HTML, script, style) are **33,894 B raw and 11,333 B gzip**, under
  ADR-0324 decision 2's 15,000 B gzip ceiling with 3,667 B to spare. The proposal's "about 7.5 kB
  gzip" was read at `cfd01de8`, before #1790, #1819 and #1820; the script has grown from 5.6 kB to
  9.9 kB gzip since.
- "Transferred" is the browser's own count (`encodedDataLength`): body plus response headers.

## Where the time goes

The page loads in four request waves, each paying the 562.5 ms of added latency at least once:
the document, then the script and style, then the strings (`i18n/en.json`, fetched by the script),
then the menu (fetched only after the strings arrive). The latency alone is about 2.25 s of each
figure. Without compression the 30 kB script and 37 kB menu add about 0.3 s of transfer at
1.44 Mbit/s, which is most of the gap between the two columns. Step 5.4's parallel read of strings
and menu removes one wave (ADR-0324 decision 1), worth about one round trip.

## How it was measured, so it can be repeated

- **Script**: [`ui/perf/guest-first-load.mjs`](../../ui/perf/guest-first-load.mjs), run from `ui/`:

  ```bash
  POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  POS_GUEST_GZIP=1 POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  ```

  It is a record, not a gate (ADR-0109), and nothing in CI runs it.
- **Server**: a local Node HTTP server serves `guest/` at the cloud's paths with the cloud's content
  security policy and `Cache-Control: no-cache`, and answers `GET /v1/qr/menu` only for the right
  `pos-table-token` header. It does not compress unless `POS_GUEST_GZIP=1`; `pos_cloud` compresses
  nothing itself (`crates/pos-cloud/src/qr_http/page.rs`).
- **Fixture**: 96 made-up dishes ("Demo dish 01" to "Demo dish 96") in VND, every fourth with a group
  of three toppings, every seventeenth sold out; the Vietnamese published number format; no person
  anywhere in it.
- **Profile**: Chrome DevTools' Slow 4G preset through the DevTools Protocol
  (`Network.emulateNetworkConditions`: 562.5 ms latency, 180,000 B/s down, 84,375 B/s up), the
  cache disabled, the CPU slowed 4× (`Emulation.setCPUThrottlingRate`; an emulation of a mid-range
  phone, not a measurement of one), a 390 × 844 mobile viewport at 3× in `en-US`.
- **One round**: a fresh browser context (a first scan, empty cache) loads `/qr/#t=<token>`. The
  first dish is the first animation frame after the first `.item` row is in the document, on the
  page's own clock, whose zero is the navigation's start. One warm-up round for the browser process
  is discarded, then 20 rounds are recorded. Percentiles interpolate linearly between ranks.
- **Machine**: an Intel Xeon @ 2.30 GHz container with 4 cores and 15 GB of memory; headless
  Chromium 159 (Playwright build 1243) through `POS_UI_CHROMIUM`.
- **Not measured**: TLS (the local server is plain HTTP, so a real first scan pays one or two more
  round trips for the handshake), DNS, and a real phone. The figures compare one version of the
  page with another on the same profile; they are not a field measurement.
