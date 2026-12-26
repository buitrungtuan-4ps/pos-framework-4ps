// `pnpm kit`: photographs the component gallery inside the pinned Playwright image (ADR-0329) and
// compares every specimen with its committed baseline in `kit-baselines/`. `pnpm kit --update`
// rewrites the baselines that differ, writes the missing ones and deletes those no specimen draws.
// Any other argument is passed to Playwright (`pnpm kit -g terminal`).
//
// Two screenshots compare only when the same browser draws them on the same fonts, so the photograph
// is always taken in the image, by this script, here and in CI (`kit-visual` in
// `.github/workflows/pr.yml`); `playwright.kit.config.mjs` refuses to run anywhere else. The host
// builds the till's rules module first (`till-rules.mjs`), because the gallery imports it and the
// image has no Rust toolchain. Needs Docker. Extra `docker run` arguments, such as a proxy's
// variables, can be given in POS_KIT_DOCKER_ARGS, separated by spaces.
//
// Bumping the image (ADR-0329 decision 1), in the pull request that bumps `@playwright/test`: set
// PLAYWRIGHT_VERSION to the version `pnpm-lock.yaml` resolves and IMAGE_DIGEST to the
// `Docker-Content-Digest` the registry answers for `/v2/playwright/manifests/v<version>-noble`,
// then run `pnpm kit --update` and commit the baselines with a `kit-baselines:` line in the body.

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** The `@playwright/test` version the image carries: `mcr.microsoft.com/playwright:v1.66.1-noble`. */
const PLAYWRIGHT_VERSION = "1.66.1";
/** That tag's index digest. The image is only ever named by it, so it cannot move. */
const IMAGE_DIGEST = "sha256:6e51ecafc37cbc4a35e851b5610767561f89e7f0de7d2e91032b74a24f854199";
const IMAGE = `mcr.microsoft.com/playwright@${IMAGE_DIGEST}`;

const ui = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const root = resolve(ui, "..");

function fail(message) {
  console.error(`kit: ${message}`);
  process.exit(1);
}

const locked = /^ {2}'@playwright\/test@([^']+)':/m.exec(readFileSync(resolve(ui, "pnpm-lock.yaml"), "utf8"));
if (locked?.[1] !== PLAYWRIGHT_VERSION) {
  fail(
    `pnpm-lock.yaml resolves @playwright/test ${locked?.[1] ?? "(none)"}, but the image is for ` +
      `${PLAYWRIGHT_VERSION}. Bump PLAYWRIGHT_VERSION and IMAGE_DIGEST in scripts/kit.mjs (ADR-0329).`,
  );
}

if (spawnSync("docker", ["version", "--format", "{{.Server.Version}}"], { stdio: "ignore" }).status !== 0) {
  fail("needs Docker with a running daemon: the gallery is photographed only in the pinned image (ADR-0329).");
}

const rules = spawnSync(process.execPath, [resolve(ui, "scripts", "till-rules.mjs")], { stdio: "inherit" });
if (rules.status !== 0) fail("the till's rules module did not build");

const args = process.argv.slice(2);
const update = args.includes("--update");
const playwrightArgs = args.filter((arg) => arg !== "--update");
const extra = (process.env["POS_KIT_DOCKER_ARGS"] ?? "").split(" ").filter((arg) => arg !== "");
// Files the container writes are handed back to whoever ran this, so a checkout stays theirs.
const owner = typeof process.getuid === "function" ? `${process.getuid()}:${process.getgid()}` : "";

// The image's own `node_modules`, in a volume: a host's may hold another platform's binaries.
const inside = [
  "set -uo pipefail",
  "npm install --global --silent pnpm@10 >/dev/null || exit 1",
  "pnpm install --frozen-lockfile --reporter=silent --store-dir /repo/ui/node_modules/.pnpm-store --config.confirm-modules-purge=false || exit 1",
  'pnpm exec playwright test --config playwright.kit.config.mjs "$@"; status=$?',
  '[ -z "$POS_KIT_OWNER" ] || chown -R "$POS_KIT_OWNER" kit-baselines test-results 2>/dev/null',
  "exit $status",
].join("\n");

const run = spawnSync(
  "docker",
  [
    "run",
    "--rm",
    "--init",
    "--volume",
    `${root}:/repo`,
    "--volume",
    `pos-kit-node-modules-${PLAYWRIGHT_VERSION}:/repo/ui/node_modules`,
    "--workdir",
    "/repo/ui",
    "--env",
    "POS_KIT_IN_IMAGE=1",
    "--env",
    `POS_KIT_UPDATE=${update ? "1" : "0"}`,
    "--env",
    `POS_KIT_OWNER=${owner}`,
    ...extra,
    IMAGE,
    "bash",
    "-c",
    inside,
    "kit",
    ...playwrightArgs,
  ],
  { stdio: "inherit" },
);
process.exit(run.status ?? 1);
