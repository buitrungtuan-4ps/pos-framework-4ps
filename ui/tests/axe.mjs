// A walk that looks at each screen it reaches under ADR-0383's checks (`packages/shared/a11y/checks.mjs`)
// and lists every fault at its end, so one run says all there is to fix.

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { expect } from "@playwright/test";

import { screenFaults, watchClicks } from "../../packages/shared/a11y/checks.mjs";
import { watchPolicy } from "./policy.mjs";

/** axe-core's own script, as text: it is loaded into the page under test and never imported. */
export const AXE = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

/**
 * A walk over `page`: `check` looks at the screen now drawn, once `shown` is on it. Where an act waits
 * for the store, `shown` is that act taking taps: a button read as it stops being dim is read wrong.
 */
export async function walkOf(page) {
  const nothingRefused = watchPolicy(page);
  await watchClicks(page);
  const seen = [];
  const found = [];
  return {
    tap: (step) => page.locator(`[data-step="${step}"]`).first().click(),
    async check(screen, shown) {
      await expect(page.locator(shown).filter({ visible: true }).first(), `${screen} is drawn`).toBeVisible();
      seen.push(screen);
      found.push(...(await screenFaults(page, AXE, screen)));
    },
    end() {
      nothingRefused();
      expect(found, "faults on the screens as drawn").toEqual([]);
      return seen;
    },
  };
}
