# The commands AGENTS.md §3 promises. `just preflight` is the only one a
# contributor needs before opening a pull request.
#
# CI calls `cargo xtask <check>` directly rather than going through `just`, so the
# pipeline does not depend on `just` being installed on a runner.

set shell := ["bash", "-euo", "pipefail", "-c"]
export CARGO_TERM_COLOR := "always"

default: preflight

# ---------------------------------------------------------------------------
# The gate. Ordered so the cheapest failure surfaces first: a contributor with a
# naming mistake should not wait for a full clippy pass to hear about it.
# ---------------------------------------------------------------------------
preflight: fmt-check conflict-markers lint-config deps-rule vendor-neutral-core print-agent-deps tls-modes permissions-declared codeowners actions-pinned changelog-check links guides-check crates gen-docs-check code-size mirrored-files solid-parity api-types hand-types token-lint repo-map i18n clippy clippy-backbone test deny
    @echo "preflight ok — ready for a pull request"

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

# Workspace pass, then the backbone pass. The second one is not redundant: a
# source-level `#![allow(clippy::unwrap_used)]` overrides a `deny` from
# [workspace.lints], so the table in Cargo.toml is not a floor. `--forbid` cannot
# be overridden — `allow` against `forbid` is error E0453 — which is what makes
# the backbone's no-panic rule unescapable rather than merely conventional.
clippy:
    cargo clippy --workspace --all-targets --all-features -- -D warnings

clippy-backbone:
    for crate in pos-core pos-ports pos-proto pos-rules; do \
        cargo clippy -p "$crate" --all-targets -- \
            -F clippy::unwrap_used -F clippy::expect_used -F clippy::panic \
            -F clippy::todo -F clippy::unimplemented \
            -F clippy::print_stdout -F clippy::print_stderr \
            -F clippy::float_arithmetic -F unsafe_code -D warnings; \
    done

build:
    cargo build --workspace --locked

# The release a development, replay or simulator edge says it is, stamped at compile time
# (`crates/pos-edge/src/version.rs`), so it runs the package versions this tree publishes
# (ADR-0189 decision 5). The release this tree will become; raise it with each release. A plain
# `cargo build` still says `0.0.0`, and a release build says its tag.
dev_edge_release := "0.14.1"

# The `minimal-edge` the browser replays drive (`ui/tests/edge.mjs`), stamped as above. It embeds
# ui/dist, so build the UI first.
build-replay-edge:
    POS_EDGE_RELEASE_VERSION={{dev_edge_release}} cargo build -p minimal-edge --locked

# Run the store binary on fakes — no database, no hardware, no config file.
# Opens http://127.0.0.1:8787/ ; Ctrl-C stops it.
run-edge:
    POS_EDGE_RELEASE_VERSION={{dev_edge_release}} cargo run -p minimal-edge

# Run pos_cloud locally, for a dev loop on the cloud tier. It needs one PostgreSQL and nothing
# else (NATS and object storage are optional and their features say they are off), e.g.
#   docker run -d --name pos-dev-pg -p 127.0.0.1:5432:5432 -e POSTGRES_USER=pos \
#     -e POSTGRES_PASSWORD=pos -e POSTGRES_DB=poscloud postgres:16.4-bookworm
# With POS_CLOUD_CONFIG unset it writes a development config once, with fresh secrets, under the
# target directory and reuses it; POS_DEV_DATABASE_URL points it at another database. To bring the
# whole cloud up on one machine with Docker Compose instead, run deploy/bootstrap.sh.
run-cloud:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -z "${POS_CLOUD_CONFIG:-}" ]; then
      dir="${CARGO_TARGET_DIR:-$PWD/target}/dev-cloud"
      export POS_CLOUD_CONFIG="$dir/cloud.toml"
      if [ ! -e "$POS_CLOUD_CONFIG" ]; then
        mkdir -p "$dir"
        hex() { od -An -N32 -tx1 /dev/urandom | tr -d ' \n'; }
        ( umask 077
          printf '%s\n' \
            '# A development config written by `just run-cloud`. Not for a deployment: deploy/bootstrap.sh writes that one.' \
            'bind = "127.0.0.1:8080"' \
            "database_url = \"${POS_DEV_DATABASE_URL:-host=localhost port=5432 user=pos password=pos dbname=poscloud}\"" \
            "admin_setup_token = \"$(hex)\"" \
            "internal_shared_secret = \"$(hex)\"" \
            "table_token_secret = \"$(hex)\"" \
            "archive_key_secret = \"$(hex)\"" \
            "integration_secret = \"$(hex)\"" > "$POS_CLOUD_CONFIG" )
        echo "wrote $POS_CLOUD_CONFIG"
      fi
      token="$(sed -n 's/^admin_setup_token = "\(.*\)"$/\1/p' "$POS_CLOUD_CONFIG")"
      echo "to enrol the first admin, open http://127.0.0.1:8080/setup with setup token $token"
      echo "(the console is a placeholder page until: cd dashboard && pnpm install && pnpm build)"
    fi
    cargo run -p pos-cloud

# Run the capacity model and the fleet scenarios (P12), printing the envelope and the
# reconciliation report. Deterministic and offline — no hardware, no clock.
simulate:
    POS_EDGE_RELEASE_VERSION={{dev_edge_release}} cargo run -q -p pos-simulator

# The template-by-country matrix (ADR-0200 decision 6): each business-type template sold end to end
# in each shipped country pack through an in-process edge. `--template <dir>` and `--country <cc>`
# narrow it to a row, a column or one cell.
matrix *args:
    POS_EDGE_RELEASE_VERSION={{dev_edge_release}} cargo run -q -p pos-simulator -- matrix {{args}}

# The till's 10 ms tap budget (ADR-0208): every act's tap to its frame ready to paint, p50 enforced
# and p95 recorded, at a 2x CPU throttle, against a release edge and a production till; a failing act
# is measured once more.
# Set `POS_UI_CHROMIUM` to use a browser already on the machine.
perf-gate:
    cd ui && pnpm build
    cargo build -p minimal-edge --release --locked
    cd ui && POS_EDGE_BIN="${CARGO_TARGET_DIR:-$PWD/../target}/release/minimal-edge" node perf/gate.mjs

# The edge's performance budgets at a large trading history (F2), in a release build. Ignored by
# `just test`, because a timing assertion in a debug build on a shared runner measures the runner.
# `POS_BENCH_HISTORY=<orders>` and `POS_BENCH_STORE=sqlite` pick the history and the store.
bench:
    cargo test -p pos-edge --release --test perf_budget -- --ignored --nocapture

test:
    cargo test --workspace --locked
    cargo test --workspace --doc

# Needs the real backing services — not fakes — reachable and pointed at by env:
#   DATABASE_URL   e.g. host=localhost port=5432 user=pos password=pos dbname=poscloud
#   S3_ENDPOINT    e.g. http://localhost:9000  (+ S3_ACCESS_KEY / S3_SECRET_KEY)
#   NATS_URL       e.g. 127.0.0.1:4222
# Each adapter's tests are behind its `integration` Cargo feature. store-postgres shares one
# database so it runs single-threaded. This mirrors the merge-to-`main` `integration` job.
test-integration:
    cargo test -p store-postgres --features integration --locked -- --test-threads=1
    cargo test -p blob-garage --features integration --locked
    cargo test -p link-nats --features integration --locked

deny:
    cargo deny --all-features check advisories licenses bans sources

# ---------------------------------------------------------------------------
# xtask-backed checks.
# ---------------------------------------------------------------------------
deps-rule:
    cargo run -q -p xtask -- deps-rule

# Proves the dependency rule fires end to end, on a throwaway copy of the tree.
deps-rule-e2e:
    bash xtask/tests/deps_rule_e2e.sh

lint-config:
    cargo run -q -p xtask -- lint-config

actions-pinned:
    cargo run -q -p xtask -- actions-pinned

# Every change file under changes/ is well-formed (ADR-0170 decision 5). `cargo xtask changelog`
# without --check folds them into CHANGELOG.md, by hand, before a release.
changelog-check:
    cargo run -q -p xtask -- changelog --check

links:
    cargo run -q -p xtask -- links
    cargo run -q -p xtask -- countries

# What a guide in docs/guides/ marks is still true to the tree (docs/guides/README.md).
guides-check:
    cargo run -q -p xtask -- guides --check

# Does what each guide says, in a scratch worktree of the last commit: its `cargo xtask new` commands,
# then its verify steps. Slow (it builds what the guides generate), so it is not part of preflight.
guides:
    cargo run -q -p xtask -- guides --run

# Every workspace crate has a README and a [package.metadata.pos] contract card, and both agree with
# cargo metadata and CODEOWNERS (ADR-0170 decisions 1 and 5).
crates:
    cargo run -q -p xtask -- crates --check

# docs/generated/ (the crate graph and the ADR index) is what the tree generates. `just gen-docs`
# rewrites it after a dependency or card changes, or an ADR is first cited or no longer cited.
gen-docs:
    cargo run -q -p xtask -- gen-docs

gen-docs-check:
    cargo run -q -p xtask -- gen-docs --check

# The size ratchet (ADR-0170 decision 3): no new file, function or parameter list over the limits,
# and nothing tools/code-size-baseline.toml lists may grow. Warns about changed files near a limit.
code-size base="origin/main":
    cargo run -q -p xtask -- code-stats --check --base {{base}}

# The files ui/ and dashboard/ share (design tokens, the contrast, i18n and ESLint scripts) live once,
# in packages/shared/, and a copy in either front end fails.
mirrored-files:
    cargo run -q -p xtask -- mirrored-files

# The till, the console and the code they share in packages/ resolve one solid-js (ADR-0320).
solid-parity:
    cargo run -q -p xtask -- solid-parity

# Each front end's generated API types came from the OpenAPI document as committed (ADR-0177): after a
# document changes, `pnpm gen:api` in ui/ and dashboard/ regenerates them. No Node is needed here.
api-types:
    cargo run -q -p xtask -- api-types --check

# Each front end mirrors no more wire types by hand than tools/hand-types-baseline.toml allows, and
# the number only falls (ADR-0177).
hand-types:
    cargo run -q -p xtask -- hand-types

# The till and the console name tokens rather than write values: arbitrary values, numeric z-*, colour
# and size literals and inline styles per file only fall from tools/token-lint-baseline.toml (ADR-0320).
token-lint:
    cargo run -q -p xtask -- token-lint

# Every path the repository map names in backticks exists, so it cannot point at a file that moved.
repo-map:
    cargo run -q -p xtask -- repo-map

# Every supported UI language is complete in both front ends, settings' words included, and a
# language a country declares but nobody has reviewed yet is named (packages/shared/i18n/languages.json).
i18n:
    cargo run -q -p xtask -- i18n

# No tracked source or document file outside vendor/ keeps a line a merge conflict left behind.
conflict-markers:
    cargo run -q -p xtask -- conflict-markers

# No external vendor's brand name may appear in pos-core / pos-proto production code — the
# automated half of the integration doctrine (ADR-0083).
vendor-neutral-core:
    cargo run -q -p xtask -- vendor-neutral-core

# The print agent links only the three workspace crates ADR-0112 allows — the rule that keeps one
# ESC/POS encoder in the tree, and domain code off a device that decides nothing.
print-agent-deps:
    cargo run -q -p xtask -- print-agent-deps

# bootstrap.sh picks a Caddyfile by name from the TLS_MODE accept-list (ADR-0090); keep the two in
# agreement, so a renamed or missing per-mode file is caught here and not on someone's box.
tls-modes:
    cargo run -q -p xtask -- tls-modes

# Every route declares who may call it: a permission, a key scope, `self`, a public reason, or any
# signed-in person with a reason (ADR-0294 decision 3).
permissions-declared:
    cargo run -q -p xtask -- permissions-declared

# CODEOWNERS against AGENTS.md §6 (ADR-0284). Add `-- --github <owner/repo>` by hand for the
# read-only branch-protection report; it never edits anything.
codeowners *args:
    cargo run -q -p xtask -- codeowners {{args}}

# Regenerate the committed snapshots and generated docs from the code that owns them.
snapshot:
    POS_UPDATE_SNAPSHOTS=1 cargo test -q -p pos-proto snapshot
    POS_UPDATE_SNAPSHOTS=1 cargo test -q -p pos-core
    POS_UPDATE_SNAPSHOTS=1 cargo test -q -p pos-cloud-config node_register

# Refuse a removal from a committed snapshot, against the base branch.
snapshot-check base="origin/main":
    cargo run -q -p xtask -- snapshot --base {{base}}

# Refuse an edit to a shipped migration or a destructive statement (ADR-0017).
migrations-check base="origin/main":
    cargo run -q -p xtask -- migrations --base {{base}}

# ---------------------------------------------------------------------------
# Release. Signing is deliberately manual, from an offline key: there must be no
# path by which a compromised pipeline can ship software to the whole fleet
# (engineering-guide.md §6). This recipe therefore runs on a maintainer's machine,
# never on a runner.
# ---------------------------------------------------------------------------
sign:
    @echo "Signing is a manual step performed from the offline USB key." && exit 1

# Deploying the cloud is the GitHub Actions `deploy` workflow (Actions -> deploy -> Run
# workflow): CI builds the images and runs deploy/bootstrap.sh on your VPS over SSH, minting
# every secret on the box (ADR-0044). There is no laptop deploy — see docs/deploy-runbook.md.
deploy:
    @echo "Deploy is the GitHub Actions 'deploy' workflow. See docs/deploy-runbook.md."
