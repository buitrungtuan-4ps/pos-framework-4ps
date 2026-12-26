---
kind: added
---
- **The guest page's first load has a recorded baseline.** `ui/perf/guest-first-load.mjs` times
  the first dish on screen and weighs every file on a throttled Slow 4G profile with a 96-dish menu,
  and `docs/metrics/guest-2026-12-baseline.md` records the figures before the region work: 3.1 s at
  p75 as the cloud serves the page, 2.8 s behind a compressing front door, both above ADR-0324's
  2.5 s trigger, and the page's own files at 11.3 kB gzip under the 15 kB ceiling.
