// The component gallery's visual regression test (`tests/kit.spec.mjs`, migration plan step 2.2,
// ADR-0329).
//
// Its own config, like the screen walk's, because it needs no edge: it serves `/__kit` from Vite's
// dev server, the one place the gallery is built (`src/main.tsx`).
//
// **Run it with `pnpm kit`, never directly.** Screenshots compare only when the same browser takes
// them on the same fonts, so `scripts/kit.mjs` runs this config inside the pinned Playwright image,
// locally and in CI, and this file refuses to run anywhere else. The baselines are committed in
// `kit-baselines/` and only `pnpm kit --update` writes them; a pull request that changes one says
// why in a `kit-baselines:` line of its body (ADR-0329 decision 3).

import { defineConfig, devices } from "@playwright/test";

if (process.env["POS_KIT_IN_IMAGE"] !== "1") {
  throw new Error("the gallery is photographed only in the pinned image: run `pnpm kit` (ADR-0329)");
}

const PORT = 5199;

export default defineConfig({
  testDir: "./tests",
  testMatch: ["**/kit.spec.mjs"],
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 60_000,
  // A check writes nothing: a specimen with no baseline fails. `--update` rewrites only the baselines
  // over the threshold and the missing ones, so an unchanged specimen keeps its bytes.
  updateSnapshots: process.env["POS_KIT_UPDATE"] === "1" ? "changed" : "none",
  snapshotPathTemplate: "{testDir}/../kit-baselines/{arg}{ext}",
  // ADR-0329 decision 4: a specimen fails when over 0.1 % of its pixels differ. The per-pixel colour
  // distance is 0.01, tighter than the record's 0.05, as the record allows: at 0.05 a token moved by a
  // few points of lightness (`--surface`, `--ink-muted`, `--accent`) still passed, and two runs in the
  // image match at zero pixels. Loosening either figure needs a new ADR.
  expect: {
    toHaveScreenshot: { animations: "disabled", caret: "hide", maxDiffPixelRatio: 0.001, threshold: 0.01 },
  },
  // Vite binds the address it is told, the one `url` polls. Left to bind `localhost`, it takes the
  // first address that name resolves to: in a container whose hosts file lists `::1 localhost` (the
  // hosted runner's Docker) that is `[::1]`, `127.0.0.1` never answers, and the run times out here.
  // Vite's own lines are piped, so a server that does not come up says where it is listening.
  webServer: {
    command: `pnpm exec vite --host 127.0.0.1 --port ${PORT} --strictPort`,
    url: `http://127.0.0.1:${PORT}/__kit`,
    stdout: "pipe",
    reuseExistingServer: false,
    timeout: 60_000,
  },
  use: {
    ...devices["Desktop Chrome"],
    baseURL: `http://127.0.0.1:${PORT}`,
    headless: true,
    trace: "off",
    video: "off",
  },
});
