---
kind: added
---
- **`cargo xtask token-lint` holds the till's and the console's untokenised values to a falling
  baseline** (ADR-0320 decision 9). It counts, per file under `ui/src` and `dashboard/src`,
  Tailwind arbitrary values, numeric `z-*`, colours by value or from the stock palette, lengths
  with a unit and inline `style=`, against `tools/token-lint-baseline.toml` (74 today), failing
  above a file's count and below it until `--write-baseline` lowers it. It runs in `just preflight`
  and in CI's `rules` job.
