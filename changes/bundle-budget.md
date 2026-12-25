---
kind: added
---
- **The till's entry, the console's entry and the guest page have a weight budget, and the front
  ends one Solid** (ADR-0320 decisions 5 and 9). `pnpm budget`, after `pnpm build` in the `ui` and
  `dashboard` CI jobs, fails a build whose entry script and stylesheets, gzipped, pass today's
  figure plus 4% (till 210,941 bytes, console 163,757), or whose `guest/` files pass 15 kB.
  `cargo xtask solid-parity`, in `just preflight` and CI's `rules` job, fails unless `ui/` and
  `dashboard/` resolve one and the same `solid-js`. This closes P16's "bundle check not in CI".
