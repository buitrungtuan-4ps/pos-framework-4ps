# Quality model: ISO/IEC 25010 characteristics and the gates that hold them

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-12-23

ISO/IEC 25010:2023 names nine product quality characteristics. For each one, this table says what
the product promises and which gate holds the promise. A promise with no gate yet is listed as a
gap. This page is an index: the source of truth for each row is the document or check it names.

| Characteristic | What we promise | Held by | Gap |
|---|---|---|---|
| Functional suitability | Every business rule lives in `pos-core` and is tested there; each till and console flow reaches its outcome | `pos-core` unit and property tests ([pos-spec.md](pos-spec.md) §14); the till and console replays (`ui/tests/replay.spec.mjs`, `dashboard/tests/replay.spec.mjs`, `pr` workflow); port contract tests | — |
| Performance efficiency | A tap is ready to paint within 10 ms at the median; the edge's hot paths stay within their budgets | `perf-gate (http)` and `perf-gate (https)` on every pull request ([ADR-0208](adr/0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md)); `just bench` nightly; sizing in [capacity-and-reliability.md](capacity-and-reliability.md) | The tap gate's p95 is recorded, not enforced, until it is calibrated on a reference machine |
| Compatibility | Additive protocol and schema changes; an older till keeps working against a newer edge | `cargo xtask snapshot` (events, permissions, routes, settings, actions, components); the OpenAPI documents held to the code ([ADR-0177](adr/0177-openapi-is-the-route-map.md)); `pos-edge-version` ([ADR-0111](adr/0111-a-second-origin-may-address-the-edge.md)) | — |
| Interaction capability (usability, accessibility) | Few taps per task; translated words; readable contrast | Step budgets ([ADR-0109](adr/0109-counting-the-taps-an-operator-makes.md)); `pnpm i18n:lint`, `i18n:parity` and `xtask i18n` (en, vi, ja); `pnpm contrast` ([wcag-contrast-audit.md](wcag-contrast-audit.md)); axe-core over every till, kiosk, guest page and console screen as drawn, in both themes (`ui/tests/axe.spec.mjs`, `ui/tests/guest.spec.mjs`, `dashboard/tests/axe.mjs`, [ADR-0383](adr/0383-axe-core-checks-every-screen-in-the-browser-suites.md)) | No automated screen-reader pass |
| Reliability | A store sells with no internet; a dead store PC is replaced in minutes; an update rolls itself back | The offline edge and its outbox ([architecture.md](architecture.md)); canary rings with self-test and rollback; the failure matrix in [capacity-and-reliability.md](capacity-and-reliability.md); the fleet simulator | — |
| Security | Least privilege per person and per key; no secret in the repository; every change audited | Each route's `x-permission` held to its handler by a test; the permission snapshot; gitleaks and `cargo deny` in CI; the ISMS in [isms/](isms/README.md) | `main` has no branch protection (ISMS A.8.32, item B8); ADR-0294's scoped roles and named refusals are not built yet |
| Maintainability | Small crates with one job each; a change lands with its documentation; no speculative code | Crate and dependency rules (`xtask deps-rule`, `vendor-neutral-core`, `crates --check`); size limits (`xtask code-stats`, [ADR-0170](adr/0170-repository-layout-code-naming-and-size-rules.md)); the naming standard, held by review ([naming-and-api.md](naming-and-api.md)); `docs-gate`; [design-principles.md](design-principles.md) | — |
| Flexibility (portability, adaptability) | The edge runs on Windows and Linux; country law and vendors are adapters, not branches in the core | Windows and Ubuntu builds in the `pr` workflow; country crates checked by `xtask countries`; ports and adapters ([architecture.md](architecture.md)) | — |
| Safety | Money is never a float and never wraps silently | `clippy.toml` bans `f32` and `f64` across the workspace; `overflow-checks = true` in release; integer minor units ([naming-and-api.md](naming-and-api.md) §3.2) | — |

When a gate is added or a gap is closed, its row changes in the same pull request.
