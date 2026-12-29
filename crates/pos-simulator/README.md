# `pos-simulator`

**Layer** `testing` · **Owners** @maintainers-architecture

## What it is

The capacity model in `docs/capacity-and-reliability.md` as code, and a virtual fleet driven through the framework's real decisions: an OTA ring rollout, an offline drain, a nightly reconciliation. It needs no hardware and no clock. The real soak on target hardware is not here.

## Owns

- The capacity model and its check against the published tables
- Fleet-scale OTA rollout scenarios over `pos_core::ota::decide_rollout`
- The behavioural stress models
- The template-by-country matrix: each business-type template sold end to end in each shipped country pack through an in-process edge (ADR-0200)
- The power-cut test's two halves (gate P5): a store that sells until its power goes, and the check that it kept what it had answered

## Depends on / used by

- **Depends on** (workspace crates): `pos-business-types`, `pos-core`, `pos-country`, `pos-country-in`, `pos-country-jp`, `pos-country-vn`, `pos-country-zz`, `pos-edge`, `pos-fakes`, `pos-ports`, `pos-proto`, `store-sqlite`.
- **Used by** (workspace crates): no workspace crate.

## Entry points

- `src/main.rs`: the report `just simulate` prints
- `src/capacity.rs`: the capacity model and `reconcile`
- `src/fleet.rs`: fleet rollout scenarios
- `src/stress.rs`: drain, backpressure and reconciliation models
- `src/matrix.rs`: the template-by-country matrix (`pos-simulator matrix [--template <dir>] [--country <cc>]`)
- `src/power_cut.rs`: the power-cut test (`pos-simulator power-cut sell <database>`, `pos-simulator power-cut check <database> <ledger>`)

## Rules

- [ADR-0048](../../docs/adr/0048-ota-rollout-model.md)
- [ADR-0200](../../docs/adr/0200-six-business-type-templates-ship-with-the-framework.md)
- [ADR-0356](../../docs/adr/0356-what-the-store-has-answered-is-on-its-disk.md)

## How to test

```bash
cargo test -p pos-simulator
just simulate
just matrix --template cafe
```
