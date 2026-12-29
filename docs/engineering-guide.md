# Engineering guide

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-08-18

How this repository is organised, tested, released, and deployed. Day-to-day rules for contributors are in [AGENTS.md](../AGENTS.md); this document explains the machinery behind them.

---

## 1. Repository strategy

One private monorepo (a Cargo workspace), because:

- The cloud and edges speak a shared protocol. Separate repositories invite silent version drift — the most expensive class of bug in a distributed system. One repository means one pull request changes both sides and CI tests them together.
- Changing a port touches several adapters; that belongs in **one atomic commit**, not a five-repository dance.
- One CI, one lint configuration, one `Cargo.lock`, reproducible builds.

Deployment manifests live in `deploy/` inside the same repository, because fork-and-deploy requires that forking *one* repository gives you everything. Sensitive access is controlled with GitHub Environments and CODEOWNERS, not by splitting repositories.

## 2. Branching

Trunk-based with short-lived branches. `main` is always releasable.

```
  feat/kds-bump ───┐
  fix/print-retry ─┼──► main ──► tag v1.4.0 ──► release/1.4.x
                   │                                │
                   └────────────────────────────────┴──► hotfix on the release branch,
                                                         then cherry-pick to main
```

Feature branches live under three days. **Release branches exist because updates roll out in rings**: when ring 1 is running 1.4.0 and `main` has moved on, an urgent fix must come from the tree actually deployed in stores. `main` and `release/*` are protected: no direct pushes, PR plus green CI plus one review, no force-push, no deletion.

Commits follow **Conventional Commits** with a crate scope — `feat(fiscal-vn): support adjusted invoices` — which generates the changelog and the version bump.

## 3. Versioning

Two independent axes, as described in [naming-and-api.md](naming-and-api.md) §11: the product SemVer and `PROTOCOL_VERSION`. The rules that matter operationally:

1. The cloud **must** support at least the two most recent protocol versions; CI has a test that proves it.
2. Protocol changes are additive. A breaking change bumps `PROTOCOL_VERSION` and runs both versions in parallel for at least two releases.
3. Migrations within a release may only add tables and columns, so adjacent versions can read one database — this is what makes automatic rollback safe.
4. A migration that changes what roles grant also queues the stores whose people have been published, a store whose configuration holds a `permissions` roster (a `staff` list) on any layer, wherever a rollback left it, in the same file as the grant, into `people_republishes`, with its own file name as the reason; the cloud then publishes those stores' people again by itself. Without it, the grant reaches no till until somebody presses **Publish** on People for every store. The statement:

   ```sql
   INSERT INTO people_republishes (tenant_id, store_id, reason, enqueued_time)
   SELECT tree.tenant_id, tree.store_id, 'NNNN_name', date_trunc('milliseconds', now())
     FROM config_trees AS tree
    WHERE EXISTS (
            SELECT 1
              FROM jsonb_array_elements(
                     CASE jsonb_typeof(tree.state -> 'layers')
                          WHEN 'array' THEN tree.state -> 'layers' ELSE '[]'::jsonb END
                   ) AS layer
             WHERE jsonb_typeof(layer -> 'permissions') = 'object'
               AND (layer -> 'permissions') ? 'staff')
   ON CONFLICT (tenant_id, store_id) DO UPDATE
      SET reason = EXCLUDED.reason, enqueued_time = EXCLUDED.enqueued_time;
   ```

## 4. Continuous integration

**On every pull request (target: under 10 minutes)**

```
no merge conflict marker in a tracked file (xtask conflict-markers)
fmt → clippy -D warnings → unit tests (core: no database, no network)
    → build matrix: linux-x86_64 + windows-x86_64
    → cargo-deny (licences, advisories, duplicates)
    → gitleaks (no secrets)
    → dependency rule test: pos-core / pos-ports allowlist only
    → neutrality: no vendor, country or currency named in the core (xtask vendor-neutral-core)
    → snapshots: public API, event schema, permission catalogue
    → UI build
```

**A pull request runs what it can affect** ([ADR-0171](adr/0171-ci-runs-what-a-change-affects.md)). The first job, `changes`, runs `cargo xtask affected --classes` over the files changed since the merge base. It sorts them into `rust`, `rust_all`, `ui`, `dashboard`, `shared`, `deploy`, `workflows` and `docs_only`, and each job runs only for the classes that can affect it:

| Job | Runs when the change touches |
|---|---|
| `rules`, `secrets`, `docs-gate`, `impact` | anything (they do not wait for `changes`) |
| `test-archive`, `test-shard`, `test-doc`, `deny`, `postgres` | Rust. `test`, the required check, always runs and passes only when the three test jobs passed, or none had anything to run. `postgres` runs `store-postgres` and then the `pos-cloud` boot test (`crates/pos-cloud/tests/boot.rs`: the real binary migrates, serves and stops) against one PostgreSQL 16 |
| `lints` | Rust or `deploy/` |
| `build` | Rust (the build), or Rust, `deploy/` or `dashboard/` (the Windows installer checks); its steps skip rather than the job, so each matrix check still reports |
| `ui`, `replay-build`, `replay-shard` | `ui/`, `packages/shared/` or Rust. `replay-build` builds the UI and `examples/minimal-edge` once; three `replay-shard` jobs each run a third of the flows against it (`--shard=k/3`); `replay`, the required check, always runs and passes only when they did, or none had anything to run |
| `dashboard` | `dashboard/`, `packages/shared/`, Rust or `deploy/` |
| `console-replay` | `dashboard/`, `packages/shared/` or Rust |
| `perf-gate` | `ui/`, `packages/shared/` or Rust. Builds the production till and a release `minimal-edge` and runs `ui/perf/gate.mjs`, the till's 10 ms tap budget at a 2x CPU throttle ([ADR-0208](adr/0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md)), as two jobs at once, `perf-gate (http)` and `perf-gate (https)`, each measuring one transport on its own runner (`POS_PERF_TRANSPORT`). It blocks a pull request whose act is over budget on either |
| `kit-visual` | `ui/` or `packages/shared/` (not Rust: the gallery's pixels do not depend on it). Builds the till's rules module, then `ui/scripts/kit.mjs` photographs the component gallery in the pinned Playwright image and compares it with the baselines committed in `ui/kit-baselines/` ([ADR-0329](adr/0329-the-gallery-is-photographed-in-a-pinned-playwright-image-against-committed-baselines.md)). It also fails a pull request that changes a baseline without a `kit-baselines: <why>` line in its body |

`crates/pos-proto`, `pos-core`, `pos-ports`, `Cargo.lock`, the root `Cargo.toml`, the toolchain and lint configs, `.cargo/`, `.config/`, `.github/`, `xtask/` and `tools/` count as all of Rust, and a file no rule names counts as everything. A push to `main` runs everything. A job skipped this way reports success to a required check. Every job is written to run anyway if `changes` itself fails, so a broken classifier runs more, never less. Run `cargo xtask affected --classes --crates` locally to see what a branch would run.

The `impact` job posts the same answer on the pull request as one comment, edited on each push rather than added again. `cargo xtask impact --base origin/main` prints it locally. It lists the path classes, the affected crates, the till and console screens whose files changed, the snapshots the change touches or the affected crates' tests check, whether `docs/generated/` is up to date, and every job with whether it runs or skips. A test in `xtask/src/impact.rs` holds its job list to `pr.yml`, so adding a job or changing a job's `if:` means changing that list too. The comment is information, not a check: posting it never fails the run, and a pull request from a fork, whose token cannot write, gets the job's step summary instead.

Within those jobs, `test`, `lints` (clippy) and `build` work on the **affected crates** only. These are the crates holding a changed file, plus every crate that depends on one of them, through normal, build or dev dependencies, transitively. The list is `--workspace` when a run-everything path changed. `cargo test --doc` runs on the affected crates that have a library. A file outside a crate that a crate compiles in or its tests read (a snapshot, a generated document, the console's i18n catalogue, the edge's installer script) counts as that crate. `READ_BY` in `xtask/src/affected.rs` lists them, and a test there fails on a read it does not list.

**On merge to main**

```
+ integration tests against real PostgreSQL and NATS service containers
+ publish to running: a package version pinned through the console's /admin calls, timed to the
  real pos-edge applying it on the wake its order request brings, under one second at p95 (dashboard/tests/publish-to-edge.mjs)
+ contract tests: every implementation of every port runs the same suite
+ simulator smoke test: virtual stores, order flow, offline/online, reconciliation
```

**Nightly**

```
+ long-running simulator soak
+ restore drill: random store backup and the cloud database restored and verified
+ cargo-audit against new advisories
```

The two checks that turn architecture into law are the **dependency rule test** (nobody can accidentally import tokio into the domain) and **cargo-deny** (nobody can accidentally introduce copyleft).

### Keeping documentation true

Documentation rots silently, so three checks run in CI: **link checking** across `docs/` and the root markdown files; the **docs-touched gate** described above; and **generated-document drift** — the OpenAPI file, permission matrix, and event catalogue are regenerated and compared, so a hand-edit or a stale artefact fails the build.

A fourth runs in `just preflight`: **guide truth**. `cargo xtask guides --check` reads the blocks a guide in `docs/guides/` marks, and fails when a `cargo xtask new` command it tells the reader to type is one the generator now refuses, when a step it says proves the result is anything but a `cargo test`, `cargo check` or `cargo xtask` command, or when code it quotes is no longer in its file verbatim. The markers are listed in [the guides' index](guides/README.md#how-a-guide-stays-true).

`just guides` (`cargo xtask guides --run`) goes further: for each guide, in a scratch worktree of the last commit, it runs the guide's `cargo xtask new` commands and then its verify steps, and fails where the guide stops working. That catches what the golden files cannot, such as a generated adapter that no longer compiles after its port changed. It builds what the guides generate, so it is not part of preflight; run it after changing a generator, a template, a port or a guide. No CI job runs it yet: until one is wired, preflight's `--check` is the gate.

Two habits carry the rest. Each document names an owner in `CODEOWNERS`, so review lands on someone accountable. And documents are written as **rules with reasons** rather than narrative: a reader should be able to check compliance without reconstructing the discussion that produced the rule.

## 5. Dependencies, licences, and independence

`deny.toml` allows MIT, Apache-2.0, ISC, BSD, and public-domain licences; warns on MPL-2.0 (currently only the serial-port crate, which is scheduled for replacement); and **hard-blocks AGPL, GPL, and SSPL** inside binaries. Duplicate versions and unknown sources are rejected.

**Vendoring is what makes "no external dependency" literal.** `cargo vendor` output is committed (or archived somewhere we control), so the repository builds offline forever — even if crates.io is unreachable or a crate is deleted, which has happened in other ecosystems. `rust-toolchain.toml` pins the compiler so a build today and a build in three years produce the same result.

Dependency updates arrive as weekly grouped pull requests and are never auto-merged.

**GitHub is also a vendor.** A daily job mirrors `main` and all tags to a second remote. Losing the GitHub account would cost convenience, not the asset.

## 6. Releases and signing

```
tag v1.4.0
   │
   ▼
CI builds both platforms, generates an SBOM, publishes hashes      ← the runner never holds a key
   │
   ▼
maintainer downloads artifacts and signs with the offline USB key (minisign)   ← deliberate manual step
   │
   ▼
signed artifacts and manifest uploaded to the release store
   │
   ▼
ring 0 (lab store) → observe → ring 1 → ring 2   (see architecture.md §4)
```

**The SBOM** is `cargo xtask sbom --out sbom.cdx.json`: CycloneDX 1.5, every crate the lockfile resolves with its version, `pkg:cargo` URL and licence, named for `POS_EDGE_RELEASE_VERSION` and byte-identical for one lockfile, so `SHA256SUMS` covers it. The release workflow does not run it yet; adding that step (and attaching the file to the release) is a change to `release.yml`, which is the owner's to make.

Manual signing with an offline key is a design decision, not missing automation: it guarantees there is no path by which a compromised pipeline can ship software to the entire fleet. When builds are fully stable this may become two signatures — a CI build key plus a maintainer promotion key — but the promotion key stays offline.

### Change history and release notes

Nothing ships without a written trail, because the people who need it most — an operator at 21:00, a contributor six months later — cannot ask the author.

| Artefact | Rule |
|---|---|
| **Commit** | Conventional Commits with a crate scope. This is what generates the changelog |
| **`CHANGELOG.md`** | Every user-visible change adds a `changes/` file naming its category, with the issue number, **in the same pull request** as the code; `cargo xtask changelog` folds them under `[Unreleased]` before a release (`changes/README.md`) |
| **Upgrade note** | Mandatory whenever `PROTOCOL_VERSION`, a migration, a permission identifier, or a default value changes. It states what breaks, what is safe, and whether rollback is safe |
| **Release notes** | Assembled per tag from the changelog plus upgrade notes. Header states product version, protocol version, MSRV. Includes one plain sentence describing what changes **for restaurant staff** |
| **Deprecations** | Listed in every release from the first announcement until removal, never fewer than two releases |
| **Hotfix** | Branches from `release/x.y`, is cherry-picked back to `main`, and appears in both release notes |

CI enforces the mechanical part: a pull request that changes `crates/**`, `ui/**` or `dashboard/**` must also add a `changes/` file (or touch `CHANGELOG.md`) or state `changelog: none` with a reason in the body (a Dependabot pull request that changes only `Cargo.toml`, `Cargo.lock`, `package.json` or `pnpm-lock.yaml` files is exempt: `cargo xtask changelog --exempt` decides), and every change file must pass `cargo xtask changelog --check`; a pull request that changes behaviour must touch `docs/**` or state `docs: none needed`. Both gates are deliberately escapable with an explicit sentence — the goal is a conscious decision, not a bureaucratic block.

**Pre-tag checklist:** CI green · change files folded with `cargo xtask changelog` · protocol backwards-compatible for two versions · migrations additive · simulator soak passed · rollback runbook re-read.

## 7. Testing strategy

| Layer | Runs | Speed | Content |
|---|---|---|---|
| Unit — pure domain | every PR | seconds | All business rules with in-memory fakes: **no database, no network, no hardware** |
| Port contract tests | every PR | tens of seconds | Every implementation of a port passes the same suite |
| Integration | on main | minutes | Real PostgreSQL and NATS in containers |
| Fleet simulator | on main and nightly | long | Virtual stores: order load, network loss, OTA rings, the reconciliation diff |
| Template-by-country matrix | a pull request touching a template or a country pack (its row or column), and nightly (all) | minutes | Each business-type template sold end to end in each country pack through an in-process edge (ADR-0200; `templates.yml`) |
| Hardware | manual, by matrix | — | Printer models, payment terminals, sudden power loss |

Only the last layer needs a human. **Property-based tests target the data-correctness laws** in [pos-spec.md](pos-spec.md) §14 — business date, line snapshots, split rounding, exclusive settlement — because those are the invariants where a subtle break costs money.

**Debug builds optimise the password hasher.** `Cargo.toml` builds `argon2` and `blake2` at
`opt-level = 3` in the dev and test profiles. Every sign-in hashes or verifies with production
Argon2id parameters, and unoptimised that dominated any test that signs someone in: the cloud's
in-process suite went from 270 s to 9 s on four cores. Results and parameters do not change.

There is deliberately **no repository-wide coverage gate**: percentage targets are easy to game, especially by generated tests. The real safety net is contract tests plus the simulator. The single exception, enabled once more than three people work here, is that `pos-core` coverage must not decrease.

## 8. Architecture decision records

`docs/adr/NNNN-title.md`, one page each: context → options considered → decision → consequences accepted. Write the ADR **before** the code for anything listed in [AGENTS.md](../AGENTS.md) §7.

Recorded so far:

| ADR | Decision |
|---|---|
| 0001 | Offline-first at the store; the cloud is never in the sales path |
| 0002 | One binary per tier (modular monolith) |
| 0003 | Cattle, not pets: activation codes plus a single-active lease |
| 0004 | All configuration lives in the cloud |
| 0005 | Country-neutral core; fiscalisation as a country module |
| 0006 | Own the boundaries: ports and adapters |
| 0007 | In-house implementation strategy (architecture.md Appendix C) |
| 0008 | PostgreSQL partitioning instead of one database per store |
| 0009 | **Licence: proprietary, internal use.** Technical discipline is unchanged — the repository stays free of copyleft dependencies so opening the source later remains possible without untangling anything. |
| 0010 | snake_case everywhere; the four deliberate deviations from Google AIP |
| 0011 | Country lives in the hostname; redirect, never proxy |
| 0012 | QR ordering is a cloud module reusing the `OrderIn` port |
| 0013 | Async strategy across the boundary: sans-I/O domain core, async ports |
| 0014 | Date, time, and timezone library for business-date derivation |
| 0021 | Corrected sixteen-port list, superseding 0006 |
| 0024 | `PROTOCOL_VERSION` negotiation on the wire |
| 0026 | Port shapes: the shared failure type, the transaction handle, and three corrections to 0013 |
| 0027 | Country modules: a bundle at `countries/<cc>/`, selected by Cargo feature |
| 0025 | Receipt-number authority is configuration; gapless only while one store authority is reachable |
| 0028 | Settlement and payment invariant: tendered vs applied, tips separate, explicit rounding, tax per class |
| 0029 | Append-command merge: terminal states win, other fields last-writer-wins on (event_time, device_id) |
| 0015 | SQLite access at the edge: `rusqlite` behind a dedicated single-writer thread |
| 0017, 0350 | One baseline per database and a ledger; edited until launch, forward-only and additive from it, held by `cargo xtask migrations` |
| 0018 | Edge HTTP/WebSocket stack: axum + tower, a `broadcast` fan-out under 50 ms, the UI embedded with `rust-embed` |
| 0030 | Edge discovery (QR raw-IP + manual, mDNS behind a trait), single-use pairing code, offline PIN against synced Argon2id hashes with a local lockout |
| 0031 | Cloud adapter transports: `async-nats` for `link-nats`; hand-rolled SigV4+HTTP for `blob-garage` (thin, soon-deleted); bounded-queue HTTP for `metrics-vm` (off the sales path) |
| 0032 | Webhooks are a signed, SSRF-guarded cursor over the event log: per-endpoint cursor (falls behind without buffering), HMAC-SHA256 over a timestamped payload with a ±5-minute replay window, https-only destinations vetted against forbidden IP ranges, and a circuit breaker with 24-hour auto-disable |
| 0033 | The four-level Tenant→Brand→Store→Device config tree: layers deep-merge (most-specific wins), deltas are RFC 7386 JSON Merge Patch (deletion via `null`, diff/apply round-trips), a version is validated against §10 inter-flag rules before publish (rejection keeps last-good), and a store more than K=20 versions behind gets a full snapshot |
| 0034 | Super-admin auth: Argon2id password (same primitive as the edge PIN) plus a mandatory RFC 6238 TOTP second factor over HMAC-SHA256 (reuses `sha2`, single-use with a ±1-step skew window); both factors evaluated with no which-failed oracle; the session cookie is host-only (`__Host-`, no `Domain`) so it never crosses subdomains |
| 0035 | Retention/PII-masking cron masks the subject store (personal field values → `[REDACTED]`, keeping `subject_id`/timestamps so invoices still reconcile) rather than deleting rows; the period is configuration (country default), never a code guess; the sweep is bounded and idempotent; erasure/access requests stay escalated, and employee data is never touched |
| 0036 | Dashboards answer from a materialised rollup, not a per-view log scan: a projector cursor folds each event once (idempotent, rebuildable by resetting the cursor) with the same `fold_event` the from-log path uses, and the dashboard read takes no `EventStore` so it is O(days) and cannot scan the log — the P7 <10ms exit |
| 0037 | Scoped per-tenant API keys for machine access to `/v1`: `pos_<id>_<secret>` bearer tokens, only `SHA-256(secret)` stored (fast hash is right for a high-entropy token, unlike the Argon2 human password), constant-time verify, bound to one tenant (isolation) and deny-by-default by scope (least privilege), revocable, optionally expiring, and shown once |
| 0020 | i18n runtime: ICU MessageFormat via `@formatjs/intl-messageformat` over the platform `Intl`; `en` is the enforced fallback; a TypeScript-AST lint bans hardcoded user-visible strings |
| 0016 | Cloud PostgreSQL access: `tokio-postgres` + `deadpool`, hand-written SQL, RLS set per transaction, no build-time database |
| 0022 | Events partitioned monthly by `business_date`; tenant isolation is RLS (a column and a policy), not the partition key; retention drops whole partitions |
| 0023 | Flat per-tenant subdomains, no country label; DNS created via the Cloudflare API is the slug-uniqueness ledger; redirect never proxy; stagger wildcard renewals above ~5 cells |
| 0019 | OpenAPI generated from the axum handlers with `utoipa`; `cargo xtask openapi --check` fails CI on drift |

The full index, including records reserved for decisions not yet taken, is in [`docs/adr/README.md`](adr/README.md).

## 9. Code and documentation rules

Design principles (SOLID, KISS, DRY, YAGNI) are stated as concrete, checkable rules in [`design-principles.md`](design-principles.md); the laws below are the mechanical subset that CI enforces.

Lint configuration is **code**, committed to the repository (`[workspace.lints]`, `rustfmt.toml`, `clippy.toml`), with strictness graded by layer:

| Layer | Enforced |
|---|---|
| `pos-core`, `pos-ports`, `pos-proto` | `forbid(unsafe_code)`, no `unwrap`/`expect`/`panic`, `deny(missing_docs)`, no `println!` (use `tracing`), dependency allowlist |
| Adapters | `unsafe` permitted for FFI but every block needs a `// SAFETY:` comment (lint-enforced); no `unwrap` on the main path; docs warn-level |
| Binaries and tests | `unwrap` allowed in tests; binaries use `anyhow` at the outermost layer |

The seven standing code rules — integer money, clock and id through ports, no blocking in async, bounded channels, events only via `TxContext`, no hardcoded user-facing strings, and naming compliance — are listed with rationale in [AGENTS.md](../AGENTS.md) §2.

**Error policy:** library crates return concrete error enums (`thiserror`), never `String`; significant results are `#[must_use]`.
**Logging:** structured `tracing` with spans; **PII is never logged**, because logs travel to the cloud.
**API stability:** the three backbone crates keep a public-API snapshot in the repository. Changing the API means updating the snapshot **in the same pull request**, which makes every change visible and reviewable. Deprecate for at least two releases before removal; the MSRV is stated and only rises in a minor version.

**Documentation has four tiers, each with one rule:** rustdoc is mandatory on public items of the backbone crates and doc examples must compile · every crate has a README following a four-part template (what it does, where it sits, how to test it, who owns it) · guides in `docs/guides/` are written for people *using* the framework (getting started, writing an adapter, adding a country module, a setting or a business area, running the simulator) · ADRs explain *why*.

The rule that ties them together: **a behaviour change updates its documentation in the same pull request**, enforced by a checkbox reviewers verify.

**Language:** code, rustdoc, and commit messages in English; store-facing runbooks may be translated for the local team.

## 10. Working with AI contributors

AI agents follow the same rules as humans, with three additional guardrails matched to three specific risks:

| Risk | Guardrail |
|---|---|
| Licence contamination (a model reproducing code of unknown origin) | Review rule: no unexplained large blocks without provenance. `cargo-deny` cannot catch this — humans must. |
| Subtle bugs that are syntactically correct and semantically wrong | The net is contract tests and the fleet simulator — not reading diffs |
| Prompt injection through issues or third-party content | Agents run without secrets and hold least privilege; one merges only under the owner's written authorisation, on green CI, and never a keys, cryptography or permissions change without a human reviewer. The release path is immune because signing keys are offline. |

Pull requests with AI assistance carry the `ai-assisted` label — for traceability, not for a lower bar. A human merges, or an agent under the owner's written authorisation on green CI (AGENTS.md §6).

## 11. Fork-and-deploy

### 11.1 Flow

```
Fork → set Secrets → Actions → "Deploy" → Run
   │
   ▼
GitHub Action:
  1. builds the pos_cloud image and compresses it
  2. connects over SSH using the repository secrets
  3. runs bootstrap.sh (idempotent):
     • installs Docker if absent
     • GENERATES operational secrets ON THE SERVER (database password, NATS seed, S3 keys)
       → stored in /opt/pos/secrets, never sent back to GitHub
     • docker compose up: pos_cloud, PostgreSQL, NATS, Garage
       (optional "monitoring" profile: VictoriaMetrics, Grafana)
     • Caddy obtains and renews TLS certificates
  4. prints the URL and a ONE-TIME setup token (24-hour expiry)
   │
   ▼
open https://admin.<domain>/setup?token=…  → create the super-admin (TOTP required)
   → /setup permanently locks itself
   → create Tenant → subdomain live immediately → invite the tenant admin by link
   → Brand → Store (sample menu + readiness checklist) → Export installer + activation code
```

### 11.2 Secrets

The names below are the ones [`deploy.yml`](../.github/workflows/deploy.yml) actually reads;
[`fork-checklist.md`](fork-checklist.md) carries the same list, and the two are meant to agree. They
did not (production-readiness **D6**): this table named a port secret the workflow never reads and
omitted two the deploy requires — one of them the reason the SSH is not trust-on-first-use.

| Secret | Required | Purpose |
|---|---|---|
| `VPS_HOST`, `VPS_USER`, `VPS_SSH_KEY` | yes | Server access (a key created solely for deployment) |
| `VPS_KNOWN_HOSTS` | yes | `ssh-keyscan <host>` output. Without it the deploy trusts whatever host answers on the first connection — trust-on-first-use, on the channel that ships the image |
| `VPS_PORT` | no | SSH port when it is not 22. **Not** `VPS_SSH_PORT` — nothing reads that name |
| `DOMAIN`, `ACME_EMAIL` | recommended | Hostname and certificate notifications |
| `TLS_MODE` | no | The TLS posture ([ADR-0090](adr/0090-tls-postures.md)): `acme-http01` (the default when unset) · `acme-dns01` · `byo-cert` · `external`. It also decides which Caddy image CI builds |
| `CF_DNS_API_TOKEN` | required by `TLS_MODE=acme-dns01`, and nothing else | ACME DNS-01: closes port 80 and issues a wildcard certificate. That mode refuses to bootstrap without it rather than falling back |

The second-tier backup target (`RCLONE_REMOTE`) is **not** a deploy secret: nothing in the workflow
reads one, and the value is installed on the box itself (gate register **A2**).

**Two-tier secret principle.** GitHub holds only the *key to the door* — SSH access and public information. **Operational** secrets are generated on the server at first boot and stay there. This means repository administrators do not automatically hold the production database password, rotating operational secrets requires no GitHub change, and forking or sharing the repository can never leak system secrets. The user experience is unchanged: four to six secrets and one button.

**Trust boundary of the setup token:** it is printed in the Actions summary, so anyone with *read* access to the repository can see it until it is used or expires. With a private repository and few collaborators this is acceptable — it is one-time and `/setup` locks itself permanently — but be explicit: **read access to the repository equals first-time setup rights.** Do not make the repository public before setup.

### 11.3 Image delivery

The Action builds the image, saves and compresses it, ships it over the **existing SSH channel**, and loads it on the server. A registry (ghcr.io) was rejected for now: a private repository implies a private registry, which means the server must hold a pull token — one more secret to rotate and one more third party in the deployment path. Save-and-load costs 30–60 seconds per deploy and needs **no new secret and no new dependency**. Switch to a registry when there are multiple servers or cells, and record it as an ADR.

Docker is the one infrastructure dependency the architecture accepts (100–200 MB), because it makes `bootstrap.sh` behave identically on every Ubuntu or Debian host — the precondition for "deploy and it just works" for people who are not us. The minimal stack is four containers, roughly 1.2–1.5 GB of RAM.

### 11.4 TLS and DNS

Caddy handles Let's Encrypt automatically; later this moves inside `pos_cloud` via `rustls-acme` and Caddy disappears.

When DNS is hosted at Cloudflare, three rules apply:

1. **Keep every record grey (DNS only).** Proxying means Cloudflare terminates TLS and can read all traffic — the same concern that led us to defer tunnels. If it is ever enabled, the SSL mode must be *Full (Strict)*.
2. **Never use the "Flexible" SSL mode**: the browser sees a padlock while the Cloudflare-to-server leg runs plain HTTP across the internet. That is worse than no TLS, because it looks safe.
3. **Prefer ACME DNS-01** with a scoped API token: it closes port 80 and issues a wildcard certificate, which is what makes per-tenant subdomains instant.

Everything needed here — DNS hosting, wildcard records, the API token — is inside Cloudflare's free tier; certificates come from Let's Encrypt at no cost.

### 11.5 Multi-tenant subdomains and the super-admin

Two administrative tiers: the **platform super-admin** (created once through `/setup`, TOTP mandatory, lives at `admin.<domain>`, manages tenants and fleet-wide settings) and **tenant admins** (invited by link, live at `<slug>.<domain>`, full control inside their tenant).

Mechanics: one wildcard DNS record, one wildcard certificate (so creating a tenant needs no certificate issuance), host-header lookup to resolve the tenant, and row-level security for isolation. Slugs are `a-z0-9-`, three to thirty characters, with reserved names blocked. **Session cookies are scoped to each subdomain** and never to the parent domain — otherwise one tenant's session would be sent to another, which is the most serious isolation failure in a multi-tenant system.

Recovery paths: a lost setup token is replaced by re-running the workflow (bootstrap is idempotent); a super-admin who loses both password and TOTP is recovered through a workflow input `reset_admin=true` that prints a one-time recovery token — the only break-glass path, and it sits behind GitHub Environment permissions.

Invitations do not require SMTP: the system generates expiring links that an admin sends over any channel.

### 11.6 Upgrade, rollback, and other lanes

Upgrading is re-running the workflow with a newer tag; rolling back is re-running it with an older one. Both directions have zero manual steps on the server. Stores are unaffected either way because they are autonomous.

Kubernetes/GKE is supported through `deploy/k8s/` with the same container images, but it is a **paid** lane that conflicts with the near-zero cost target — and its default persistent disks are network storage, so local SSD must be selected explicitly. The recommended default remains a single VPS.

## 12. Governance and risk

| Risk | Control |
|---|---|
| GitHub account loss | Daily mirror to a second remote |
| GitHub Actions supply chain | **Pin every action to a commit SHA**, not a tag; minimise third-party actions |
| Bus factor of one | At least two maintainers with release rights and access to the spare signing key; every procedure lives in a runbook, not in someone's head |
| crates.io outage or a deleted crate | Vendored dependencies |
| Secret leakage | Secret scanning, push protection, and signing keys that never touch CI |
| Low-quality AI contributions | §10 |

Two more files live at the repository root: `MAINTAINERS.md` (who holds which rights) and `SECURITY.md` (how to report a vulnerability).

**Process scales with the team.** Machine-enforced rules are on from the first commit because they cost nothing to run. Human-operated process — full RFCs, review SLAs, the `pos-core` coverage gate — is written down now and **activated when more than three people work here regularly**. One exception is active immediately: an ADR before code for anything touching ports or the protocol.

## 12b. Keeping documentation current

Documentation lives in the repository and moves with the code that it describes.

- **Same-PR rule.** A change in behaviour and its documentation land together. The pull-request template asks explicitly; CI flags pull requests touching `crates/pos-core`, `crates/pos-proto` or the HTTP surface with no change under `docs/`.
- **Header on every document:** `Status` (draft / accepted / superseded), `Owner`, `Last reviewed`. A document unreviewed for two releases is raised in the release checklist: `cargo xtask reviewed` lists them. Move a date only after reading the document against the code.
- **Generated, not transcribed.** OpenAPI, the permission matrix, the event catalogue and the design-token table are produced from code. Hand-copying them into prose is prohibited, because copies rot.
- **Automated checks:** internal link checker; snapshot drift (API, events, permissions); generated-OpenAPI diff; a scan for `TODO` markers older than one release.
- **Three artifacts, three jobs.** `docs/**` = how it is now · `docs/adr/**` = why we decided · `CHANGELOG.md` = what changed. Keep each in its lane.
- **Languages.** Code, rustdoc, commits, specifications: English. Store-operator runbooks and release notes for restaurant staff: local language.

## 12c. Change history and release notes

**Every version is traceable by anyone, without reading diffs.**

- `CHANGELOG.md` follows Keep a Changelog (Added / Changed / Deprecated / Removed / Fixed / Security). Each pull request writes its entries as `changes/` files, folded in before a release by `cargo xtask changelog`: one entry per user-visible change, written for the reader.
- **Every tag ships release notes** containing: Highlights · **Upgrade notes** (database migrations, `PROTOCOL_VERSION` change, new or changed default configuration, required manual steps) · Breaking changes · Fixed · Known issues · the artifact hashes and signature.
- **Mandatory entries:** anything touching the wire protocol, a migration, a permission identifier, a default configuration value, or fiscal behaviour.
- **Hotfixes** cut from `release/x.y` carry their own notes and are cherry-picked back to `main` in the same pull request that documents them.
- **Two audiences.** Engineering notes in English in the release; a short operator summary in the local language for store managers, describing what they will see on screen.
- **Deprecation is announced, not sprung:** a public API field, event, or permission is marked deprecated in the release notes for at least two releases before removal, and removal is itself a headline entry.

## 13. Build order

| Phase | Work | Outcome |
|---|---|---|
| **Week 0–1** (before product code) | Workspace skeleton with the correct boundaries and the dependency-rule test · pinned toolchain · `justfile` · `deny.toml` · PR pipeline · branch protection and CODEOWNERS · `AGENTS.md`, `CONTRIBUTING.md`, templates · two signing keypairs stored per architecture.md §4 · repository mirror · ADRs 0001–0009 | A repository where the rules enforce themselves |
| **First month** | `pos-core` state machine and the four data-correctness laws first · contract tests for `EventStore`, `MessageLink`, `PrinterDriver` · `examples/minimal-edge` · first guides · `MAINTAINERS.md`, `SECURITY.md` | An outsider — human or AI — can write an adapter using only what is in the repository |
| **Before 50 stores** | Fleet simulator · automated fork-to-UI end-to-end test · adapter template (extracted when writing the *third* adapter, not before) | Load and rollout risks are provable without risking real stores |
| **When the team exceeds three** | RFC process · review SLA · `pos-core` coverage gate | Heavier process arrives exactly when it starts paying for itself |

Nothing in phase one produces product code, yet skipping it means retrofitting every rule into code that already exists.
