---
kind: added
---
- **The till's and the console's entries have a weight budget, each guest catalogue too, and the front
  ends one Solid** (ADR-0320 decisions 5 and 9). `pnpm budget`, after `pnpm build` in the `ui` and
  `dashboard` CI jobs, fails a build whose entry script and stylesheets, gzipped, pass today's
  figure plus 4% (till 210,941 bytes, console 163,757). Each of the guest page's
  catalogues gets its own ceiling (1,187 bytes gzip) beside the page's 15 kB (ADR-0324).
  `cargo xtask solid-parity`, in `just preflight` and CI's `rules` job, fails unless `ui/` and
  `dashboard/` resolve one and the same `solid-js`. This closes P16's "bundle check not in CI".
