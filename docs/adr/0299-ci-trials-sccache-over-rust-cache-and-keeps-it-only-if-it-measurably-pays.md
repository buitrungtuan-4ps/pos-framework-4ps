# ADR-0299 — CI trials sccache on top of rust-cache, and keeps it only if a measurement shows it pays

**Status** Proposed: waits on the measurement in decision 4 and the owner's go · **Owner**
@maintainers-architecture · **Date** 2026-12-23 · Extends
[ADR-0171](0171-ci-runs-what-a-change-affects.md) decision 1, which named "rust-cache or sccache"

## Context

A `pr` run's wall time has a median of 7.6 min and a p90 of 11.5 min. Three critical paths end
within about 35 s of each other: `perf-gate`, `replay-build` → `replay`, and `test-archive` →
`test`. So a saving counts only if it shortens all three.

Each job restores its own `Swatinem/rust-cache`, saved from `main` only. That cache holds the
dependencies and not the workspace crates, which rust-cache leaves out "since doing so is generally
not effective". The reason is that cargo judges path crates fresh by mtime, and a checkout resets
every mtime. So `lints`, `build`, `test-archive`, `test-doc`, `replay-build`, `console-replay` and
`perf-gate` each compile the workspace crates again. `CARGO_INCREMENTAL=0`, no debug info, and mold
are already in place.

sccache keys each `rustc` call on a hash of its inputs, not on mtimes. It has two limits that cap
what it can give us here. It does not cache a call that links: binaries, test targets (`--test` has
no crate type), build scripts, or the `perf-gate` release binary's thin-LTO link with
`codegen-units = 1`. And the jobs run in parallel, so they rarely reuse each other's output within
one run. The gain comes from unchanged workspace crates that `main` has already compiled.

## Options considered

| | Option | For | Against |
|---|---|---|---|
| A | Keep rust-cache only (today) | Nothing to add. It is the common default for Rust on GitHub-hosted runners, and it makes one cache call per job | Workspace crates are rebuilt in every job |
| B | rust-cache with `cache-workspace-crates` | No new tool | mtime fingerprints make most of the cached crates stale after a checkout. It costs bigger blobs for little gain |
| C | **sccache, using the GitHub Actions cache, on top of rust-cache** | Keys on content, so a crate is reused whenever its inputs match `main`'s. Fits every job through `rust-setup`, so it helps all three paths at once | A tool, plus a third-party action (`mozilla-actions/sccache-action`) that exports the cache token to later steps. One cache request per compile, against GitHub's cache rate limit, and a 429 is treated as a miss. No byte cap of its own on that backend. Nothing linked is cached |
| D | cargo-chef-style layers (Docker) | Its own layer cache | Built for images. CI builds on the runner, so it would mean rebuilding the pipeline around Docker |
| E | One job builds `target/` and the others download it | Compiles once | Adds a `needs:` hop of 25–45 s, plus a GB-sized artifact upload and download on every path. Builds use different profiles and features |

## Decision

1. **Option C, as a trial.** `rust-setup` installs sccache through `mozilla-actions/sccache-action`,
   pinned by commit SHA, with the sccache version pinned too. It sets `RUSTC_WRAPPER` *after*
   rust-cache has restored, so rust-cache's keys, which hash every `RUST*` variable, stay the same.
2. **Writes come from `main` only**, as rust-cache's do (ADR-0171 decision 1). On pull requests,
   `SCCACHE_GHA_RW_MODE=READ_ONLY`. That is the bound on size: only `main` adds entries, under a
   `SCCACHE_GHA_VERSION` namespace that can be bumped to purge them. GitHub evicts anything unread
   for 7 days, and the repository's 10 GB limit evicts least-recently-used first.
3. **sccache failing never fails a build.** A miss, a 429 or a cache error compiles normally.
4. **Rollback rule.** The trial is measured on its pull request against the baseline, per job and
   as wall time, with run-everything runs compared with run-everything runs. It is kept only if the
   median wall time drops by at least ~60 s and no new flakiness appears. Otherwise it is reverted
   and this record is marked Superseded. The rule applies again after a month on `main`, and also
   if rust-cache restores begin to miss because of eviction.

## Consequences accepted

- The expected saving is smaller than "compile once". Test targets, binaries and LTO links still
  compile in every job, and a change to `pos-core` or `pos-proto` misses almost everything after it.
- Pull requests read but never write, so a pull request's second push does not reuse its first.
  We accept this to keep the cache bounded and `main`'s entries unpolluted.
- The cache token is visible to the build steps that follow the action. On a pull request, GitHub
  confines writes to that pull request's own scope, so it cannot poison `main`.
- `release.yml`, signing and branch protection are not touched.
