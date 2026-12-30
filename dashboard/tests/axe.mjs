// The console's walk under ADR-0383's checks (`packages/shared/a11y/checks.mjs`): it opens every screen
// of `src/state/screens.ts` once, on a desktop, and lists every fault, so one run says all there is to
// fix. It runs inside the console's replay, which holds the one cloud and the one sign-in.

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { expect } from "@playwright/test";

import { screenFaults, watchClicks } from "../../packages/shared/a11y/checks.mjs";
import { SCREENS } from "../src/state/screens.ts";

/** axe-core's own script, as text: it is loaded into the page under test and never imported. */
export const AXE = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

/**
 * Counts the reads `page` has out. The function it returns waits until none is, and none has followed
 * within two frames: a button held while its screen reads fades back in when the answer lands, and a
 * colour caught halfway is not the screen as drawn.
 */
function watchReads(page) {
  const out = new Set();
  page.on("request", (request) => {
    if (["fetch", "xhr"].includes(request.resourceType())) out.add(request);
  });
  for (const over of ["requestfinished", "requestfailed"]) page.on(over, (request) => out.delete(request));
  const frames = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  return () =>
    expect(async () => {
      for (let still = 0; still < 2; still += 1) {
        expect([...out].map((request) => request.url())).toEqual([]);
        await frames();
      }
    }).toPass({ intervals: [20], timeout: 10_000 });
}

/** The faults on the sign-in page and on every screen, for the tenant and store of `context`. */
export async function faultsOfTheConsole(signedOut, signedIn, { consoleURL, tenant, store }) {
  await watchClicks(signedOut);
  await signedOut.goto(`${consoleURL}/login`);
  await expect(signedOut.locator('input[autocomplete="one-time-code"]')).toBeVisible();
  const found = await screenFaults(signedOut, AXE, "/login");

  await watchClicks(signedIn);
  const everyReadAnswered = watchReads(signedIn);
  for (const { path, tenantScoped } of Object.values(SCREENS)) {
    const at = tenantScoped ? `/t/${tenant}${path === "/" ? "" : path}?store=${store}` : path;
    await signedIn.goto(`${consoleURL}${at}`);
    await expect(signedIn.locator("main h1").first(), `${path} is drawn`).toBeVisible();
    await expect(signedIn.locator("main .animate-pulse"), `${path} has its data`).toHaveCount(0);
    await everyReadAnswered();
    found.push(...(await screenFaults(signedIn, AXE, path)));
  }
  return found;
}
