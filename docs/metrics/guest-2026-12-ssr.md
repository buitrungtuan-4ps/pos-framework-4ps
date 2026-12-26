# Guest page first load, December 2026, with the menu drawn by the cloud

**Status** Accepted · **Owner** @maintainers-architecture · **Measured** 2026-12-26

The "after" measurement for
[ADR-0330](../adr/0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md),
the record ADR-0324 decision 7's trigger called for. It uses the same script, profile, 96-dish menu
and number of rounds as [the baseline](guest-2026-12-baseline.md) and
[the region work](guest-2026-12-regions.md). The page is now measured at two addresses:

- **The store address**, `/qr/s/<store_ref>/#t=<token>`, which new codes hold. The cloud draws the
  menu into the document, and the page adopts it when the table's read answers the same `ETag`.
- **The old address**, `/qr/#t=<token>`, which codes printed before #1884 hold.

This file records one moment and is not regenerated.

**Measured at** `c44ad61` on `main` (#1884). The pages are the ones `crates/pos-cloud/src/qr_http/page.rs`
serves. The document at the store address is
[`ui/perf/guest-store-page.html`](../../ui/perf/guest-store-page.html): what the cloud draws for
the fixture, held equal to the code by `the_perf_store_page_is_what_the_cloud_draws`.

## Result

**At the store address the first dish is on screen in 1.3 s at p75, uncompressed and behind
gzip.** That is under ADR-0330's target of 2.0 s and ADR-0324's trigger of 2.5 s, and 2.4 s and
1.8 s earlier than after the region work. At the old address nothing has improved: the page is
where the region work left it, about 0.1–0.2 s later. That is why the console asks for old codes to
be reprinted (ADR-0332).

| Figure | Regions, no compression | **Store address, no compression** | Old address, no compression | Regions, gzip | **Store address, gzip** | Old address, gzip |
|---|---|---|---|---|---|---|
| First dish on screen, p50 | 3,652 ms | **1,291 ms** | 3,780 ms | 3,145 ms | **1,340 ms** | 3,302 ms |
| First dish on screen, **p75** | 3,722 ms | **1,323 ms** (−2,399) | 3,853 ms (+131) | 3,163 ms | **1,366 ms** (−1,797) | 3,359 ms (+196) |
| First dish on screen, p95 | 3,828 ms | 1,369 ms | 3,902 ms | 3,192 ms | 1,383 ms | 3,427 ms |
| Min / max over 20 rounds | 3,505 / 3,829 ms | 1,233 / 1,422 ms | 3,624 / 3,946 ms | 3,104 / 3,205 ms | 1,255 / 1,446 ms | 3,175 / 3,478 ms |
| First Add button usable, p75 | (= first dish) | 3,763 ms | 3,853 ms | (= first dish) | 3,583 ms | 3,359 ms |
| Requests | 12 | 12 | 12 | 12 | 12 | 12 |
| Bytes transferred | 96,834 | 126,019 | 97,619 | 26,638 | 28,681 | 26,933 |
| Against ADR-0330's 2.0 s target | | **677 ms under** | 1,853 ms over | | **634 ms under** | 1,359 ms over |

"First Add button usable" is new in this run: the first frame after a dish's Add button is enabled.
At the store address that happens once the table's own read has answered, the same
module-and-read chain as before. At the old address it is the same moment as the first dish.

Behind gzip the store address is about 40 ms later than without compression. Two runs of the same
kind before (the regions file's note) spread by about 0.1 s, so the difference is within the noise.

### Weight

| File | Raw bytes | gzip bytes (level 6) | Transferred, no compression | Transferred, gzip |
|---|---|---|---|---|
| `/qr/s/<store_ref>/`, the drawn document | 28,922 | 2,045 | 29,378 | 2,524 |
| `/qr/` (`index.html`), the old address only | 524 | 298 | 978 | 776 |
| `/qr/style.css` | 4,545 | 1,590 | 4,999 | 2,068 |
| `/qr/app.js` | 6,123 | 2,446 | 6,584 | 2,931 |
| `/qr/store.js` | 1,261 | 663 | 1,722 | 1,147 |
| `/qr/ui.js` | 7,714 | 3,191 | 8,175 | 3,676 |
| `/qr/lang.js` | 1,085 | 591 | 1,546 | 1,075 |
| `/qr/menu.js` | 8,731 | 3,158 | 9,192 | 3,643 |
| `/qr/cart.js` | 7,009 | 2,720 | 7,470 | 3,205 |
| `/qr/status.js` | 3,878 | 1,549 | 4,339 | 2,034 |
| `/qr/money.js` | 6,137 | 2,308 | 6,598 | 2,793 |
| `/qr/i18n/en.json` | 2,577 | 850 | 3,024 | 1,320 |
| `GET /v1/qr/menu`, 96 dishes, 6 categories | 42,519 | 1,769 | 42,992 | 2,265 |

- **The page's own files** are 47,007 B raw and 18,510 B gzip, as `page.rs`'s ceiling test counts
  them. That is 434 B under ADR-0332's 18,944 B ceiling.
- The drawn document is within ADR-0330 decision 9's budget: 28,922 B raw (of 40,960) and 2,045 B
  gzip (of 6,144).
- Against the regions file, `app.js`, `menu.js` and `style.css` grew by the hydration and the
  anchor chips, and `cart.js` shrank by the removed `Math.random` fallback.

## Where the time goes

At the store address the first dish needs **one** request wave: the document, which carries the
rows. Latency (562.5 ms) plus 29 kB at 1.44 Mbit/s, or 2.5 kB behind gzip, and the slowed CPU's
first layout account for the 1.3 s.

**The biggest cost left is the time until a dish can be added.** That takes 3.6–3.8 s at p75. It is
the same five waves as before (the document; style and `app.js`; the six modules; `money.js`; then
the strings and the menu read), and the menu read alone is 43 kB uncompressed. Flattening the module
chain (preloading the modules from the shell, or importing `money.js` from `app.js`) would win back
a wave or two, about 0.5–1.1 s. That is tuning, and is not done here.

At the old address the extra 0.1–0.2 s against the region work is the hydration code (#1884) and
the `pos-guest-address` header, on the same five waves.

## How it was measured, so it can be repeated

- **Script**: [`ui/perf/guest-first-load.mjs`](../../ui/perf/guest-first-load.mjs), run from `ui/`:

  ```bash
  POS_GUEST_ADDRESS=store POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  POS_GUEST_ADDRESS=store POS_GUEST_GZIP=1 POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  POS_GUEST_ADDRESS=table POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  POS_GUEST_ADDRESS=table POS_GUEST_GZIP=1 POS_UI_CHROMIUM=/opt/pw-browsers/chromium node perf/guest-first-load.mjs
  ```

  It is a record, not a gate (ADR-0109), and nothing in CI runs it.
- **What changed in the script**:
  - `POS_GUEST_ADDRESS` chooses the address.
  - At the store address the script serves the committed drawn document. It does not verify the
    store reference's tag.
  - The menu answer carries the `ETag` the document is tagged with, so the page adopts the rows as
    it does against the cloud.
  - The fixture is read from [`ui/perf/guest-menu-96.json`](../../ui/perf/guest-menu-96.json)
    rather than generated in the script, so the cloud's test can draw the same menu. Its content is
    unchanged.
  - The report adds `firstAddMs` and `storePage`.
- **Fixture**: the made-up 96 dishes ("Demo dish 01" to "Demo dish 96") in six categories, as the
  regions file describes. No person appears anywhere in it.
- **Profile, rounds and machine**: as the baseline's.
  - Chrome DevTools' Slow 4G: 562.5 ms latency, 180,000 B/s down, 84,375 B/s up.
  - The cache disabled, the CPU slowed 4×, a 390 × 844 mobile viewport at 3× in `en-US`.
  - One discarded warm-up round, then 20 rounds, each in a fresh browser context.
  - An Intel Xeon @ 2.30 GHz container with 4 cores, headless Chromium (Playwright build 1243).
- **Not measured**, as before: TLS, DNS, the cloud's own time to draw or serve from its cache, and a
  real phone. The figures compare one version of the page with another on the same profile; they
  are not a field measurement.
