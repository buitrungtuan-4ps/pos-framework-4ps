// The component gallery's visual regression test (`tests/kit.spec.mjs`, migration plan step 2.2).
//
// Its own config, like the screen walk's, because it needs no edge: it serves `/__kit` from Vite's
// dev server, the one place the gallery is built (`src/main.tsx`). Run it with `pnpm kit`.
//
// **Local only, for now.** Screenshots compare only when they are taken by the same browser on the
// same fonts, which is what a pinned container image gives CI; which image, and where the baselines
// are kept and how they are updated, are not decided yet. Until they are, the baselines are written
// on the first run into `kit-baselines/`, which git ignores, so a person compares their change
// against their own machine's picture of `main`: run `pnpm kit` on `main`, then on the branch.

import { defineConfig, devices } from "@playwright/test";

const PORT = 5199;

export default defineConfig({
  testDir: "./tests",
  testMatch: ["**/kit.spec.mjs"],
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [["list"]],
  timeout: 60_000,
  // A specimen with no baseline yet is photographed and passes; one with a baseline must match it.
  updateSnapshots: "missing",
  snapshotPathTemplate: "{testDir}/../kit-baselines/{arg}{ext}",
  expect: { toHaveScreenshot: { animations: "disabled", caret: "hide", maxDiffPixels: 0 } },
  webServer: {
    command: `pnpm exec vite --port ${PORT} --strictPort`,
    url: `http://127.0.0.1:${PORT}/__kit`,
    reuseExistingServer: false,
    timeout: 60_000,
  },
  use: {
    ...devices["Desktop Chrome"],
    baseURL: `http://127.0.0.1:${PORT}`,
    headless: true,
    ...(process.env["POS_UI_CHROMIUM"] === undefined
      ? {}
      : { launchOptions: { executablePath: process.env["POS_UI_CHROMIUM"] } }),
    trace: "off",
    video: "off",
  },
});
