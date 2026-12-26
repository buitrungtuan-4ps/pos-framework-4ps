// The browser half of the step gate ([ADR-0109](../docs/adr/0109-counting-the-taps-an-operator-makes.md)).
//
// One project, headless Chromium, one worker: each test starts its own `examples/minimal-edge` and
// sells against it, so the flows must not interleave on a shared store. There is no `webServer` here
// on purpose — the harness starts the edge itself, because the pairing code and the demo badge are
// read out of the process's own output rather than written down a second time (`tests/edge.mjs`).
//
// No retries. A replay that passes on the second attempt is telling you something about the flow,
// and a gate that hides it is the gate the whole record argues against.

import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  // The screen walk is a record, not a gate, and it costs minutes (`pnpm screens`, which uses
  // `playwright.screens.config.mjs`). A pull request should not pay for it here.
  // The gallery's photographs (`pnpm kit`, `playwright.kit.config.mjs`) need no edge and compare
  // only on a pinned image; they are not a replay either.
  testIgnore: ["**/screens.spec.mjs", "**/kit.spec.mjs"],
  // `fullyParallel` is what lets `--shard=k/3` split this one spec file by test rather than by file,
  // so CI can run the flows in three jobs (ADR-0171). It does not overlap them: `workers: 1` keeps
  // one test at a time within a run, each against its own edge.
  fullyParallel: true,
  workers: 1,
  retries: 0,
  forbidOnly: Boolean(process.env["CI"]),
  // `list` for a person watching the run; `json` so a failure can be read back without scrolling
  // — CI turns it into the job summary, where it survives whatever else the log carries.
  reporter: [["list"], ["json", { outputFile: "test-results/report.json" }]],
  // Generous, because each test boots a fresh edge (a second or two) before it taps anything. It is
  // not a performance assertion: ADR-0109 deliberately asserts no timing, because "fast enough" on a
  // shared runner is a number about the runner.
  timeout: 60_000,
  expect: { timeout: 10_000 },
  use: {
    ...devices["Desktop Chrome"],
    headless: true,
    // Normally Playwright brings its own browser (`playwright install chromium`, which the CI job
    // runs). `POS_UI_CHROMIUM` points it at one that is already on the machine instead — an
    // air-gapped runner, a distro package, a sandbox with the download blocked. Unset everywhere it
    // is not needed, so the default path stays the ordinary one.
    ...(process.env["POS_UI_CHROMIUM"] === undefined
      ? {}
      : { launchOptions: { executablePath: process.env["POS_UI_CHROMIUM"] } }),
    // On a failure the trace is the difference between "a tap did not land" and knowing which.
    trace: "retain-on-failure",
    video: "off",
    // `POS_EDGE_TLS=1` replays every till test over HTTPS (ADR-0281 decision 6), on the
    // demonstration store's throwaway root, which this browser has not been asked to trust; only
    // that trust decision is skipped.
    ignoreHTTPSErrors: process.env["POS_EDGE_TLS"] === "1",
  },
});
