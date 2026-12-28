# Till boot to the floor, December 2026 (phase 6)

**Status** Accepted · **Owner** @maintainers-architecture · **Measured** 2026-12-28

The measurement the UI plan's phase 6 asks for before the till's rare screens are taken out of its
entry (step 6.2), with the inactive languages' change (step 6.1) measured on the same harness. It
records one moment and is not regenerated.

**Measured** against three production builds of the till: `main` at `51285f28e`; the inactive
languages lazy (#1964) on the same commit; and the rare screens lazy (this pull request) on
`3d982c6e1`, two commits later (an ADR, and the counter's double-tap guard, neither on the boot path).

## How it was measured

- An Intel Xeon container with 4 cores (`nproc` = 4) and 15 GB of memory, shared with other builds:
  its load average was 2 to 7 during the runs quoted below, and up to 15 during earlier runs, which
  are left out (see "Noise").
- Chrome for Testing 159, headless, through Playwright.
- A release `minimal-edge` (the demonstration store) serving the till from disk (`dev-ui`), so one
  binary served each build in turn with the edge's own headers (`assets/` immutable).
- **Boot** is the time from the navigation's start to the first frame, after a `requestAnimationFrame`,
  in which the floor shows a table card with the store loaded (`[data-store="loaded"]
  [data-outcome="floor"] [data-step="onCard"]`): the first interactive floor, on a paired device
  with a signed-in person.
  - **Warm**: a reload, the HTTP cache primed (immutable chunks, revalidated `index.html`). What a
    till that restarts during the day does.
  - **Cold**: a new browser context holding the same device token and session, with an empty HTTP
    cache. What the first load after an OTA, or on a fresh device, does.
- **Main-thread time** is Chrome DevTools Protocol `Performance.getMetrics` `TaskDuration` at the
  same moment.
- The CPU slowed 4× (`Emulation.setCPUThrottlingRate`, the main thread only), as a stand-in for a
  low-end store PC, as in [till-latency-2026-11-baseline.md](till-latency-2026-11-baseline.md).
- Three passes, the builds interleaved within each pass; per pass and build, two edges, five warm
  reloads and five cold loads each: 30 samples per figure. Medians, with the interquartile range.

## The figures (4×)

| Build | Till entry, gzip | Warm boot p50 (p25–p75) | Cold boot p50 (p25–p75) | Cold main-thread p50 |
|---|---|---|---|---|
| `main` | 214,461 B | 188 ms (176–243) | 418 ms (401–440) | 367 ms |
| Rare screens lazy | 193,248 B | 182 ms (176–221) | **372 ms (361–398)**, −46 ms | 339 ms, −28 ms |
| Inactive languages lazy, English store | 177,915 B | 189 ms (177–209) | **385 ms (372–406)**, −33 ms | 340 ms, −27 ms |
| `main`, Vietnamese store | 214,461 B | 185 ms (173–207) | 407 ms (388–428) | 355 ms |
| Inactive languages lazy, Vietnamese store | 177,915 B + 17,870 B | 188 ms (179–208) | 404 ms (384–420) | 348 ms |

The rare screens taken out are Setup, Pairing, Claim, Devices, Shift, and the kitchen board and the
pass (`Kds`, `Expo`): 21.2 kB gzip, Shift alone 14.5 kB. Records stays in the entry, because the
order screen's custom fields draw with its inputs; Today, Tabs and Confirm are opened every service
and stay too.

## What it says

- **A cold boot is about a ninth faster with the rare screens lazy** (−46 ms at 4×), and the
  main-thread time falls with it. **A warm reload does not change** (−6 ms, inside the noise): with
  the chunks cached, the entry's parse is cheap, and the rest of a boot is the store's reads.
- **The inactive languages lazy make an English store's cold boot about a twelfth faster** and leave
  a Vietnamese store's boot where it was: the catalogue it needs is loaded before the first render,
  one request to its own edge, and what is saved in parsing pays for it.
- Neither moves the tap gate: no act's code changed.

## Noise

At 2× on the same container, under a load average of 10 to 15 from other builds, 80 interleaved
samples gave the rare screens −48 ms cold and −4 ms warm, but the last 40 of them alone +23 ms cold
and +6 ms warm. A wall-clock boot on a shared runner is a figure about the runner
(ADR-0109); the 4× figures above were taken with the container quiet, and the main-thread time,
which other processes move least, falls in every quiet run. A reference store PC should repeat this
before anyone leans on the size of the gain rather than its sign.
