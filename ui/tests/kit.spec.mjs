// The component gallery, photographed (`src/kit/gallery/Gallery.tsx`, ADR-0320 decision 9): each
// specimen on each device class the till ships for, in each theme, compared with its baseline
// committed in `kit-baselines/` (ADR-0329; `playwright.kit.config.mjs` says how they are taken).
//
// The width and the root's `data-device-class` both name the class, so a specimen is drawn the same
// whether its variants read the width or the attribute.

import { existsSync, readdirSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { expect, test } from "@playwright/test";

const BASELINES = fileURLToPath(new URL("../kit-baselines/", import.meta.url));
const UPDATE = process.env["POS_KIT_UPDATE"] === "1";

/** A specimen's baseline file name on one device class in one theme. */
function baselineName(specimen, device, theme) {
  return `${specimen.replace("/", "--")}--${device}--${theme}.png`;
}

/**
 * The baselines for this device class and theme that no specimen draws any more: `--update` deletes
 * them, a check fails on them (ADR-0329 decision 3), so a removed state does not leave its picture.
 */
function orphans(names, device, theme) {
  const suffix = `--${device}--${theme}.png`;
  const drawn = new Set(names.map((name) => baselineName(name, device, theme)));
  const files = existsSync(BASELINES) ? readdirSync(BASELINES) : [];
  return files.filter((file) => file.endsWith(suffix) && !drawn.has(file));
}

const DEVICES = [
  { name: "phone", width: 390, height: 844 },
  { name: "tablet", width: 820, height: 1180 },
  { name: "terminal", width: 1366, height: 768 },
];

const THEMES = ["light", "dark"];

for (const device of DEVICES) {
  for (const theme of THEMES) {
    test(`the gallery: ${device.name}, ${theme}`, async ({ browser }) => {
      const context = await browser.newContext({
        viewport: { width: device.width, height: device.height },
        colorScheme: theme,
        reducedMotion: "reduce",
        hasTouch: true,
      });
      const page = await context.newPage();
      try {
        await page.goto(`/__kit?class=${device.name}&theme=${theme}`);
        await expect(page.locator('[data-outcome="kit-gallery"]')).toBeVisible();
        await expect(page.locator("html")).toHaveAttribute("data-device-class", device.name);
        const specimens = page.locator("[data-specimen]");
        const names = await specimens.evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-specimen")));
        expect(names.length).toBeGreaterThan(0);
        // Soft, so one run reports every specimen that differs, not only the first.
        for (const name of names) {
          const specimen = page.locator(`[data-specimen="${name}"]`);
          await specimen.scrollIntoViewIfNeeded();
          await expect.soft(specimen).toHaveScreenshot(baselineName(name, device.name, theme));
        }
        const stale = orphans(names, device.name, theme);
        if (UPDATE) {
          for (const file of stale) rmSync(`${BASELINES}${file}`);
        } else {
          expect(stale, "baselines no specimen draws: run `pnpm kit --update`").toEqual([]);
        }
      } finally {
        await context.close();
      }
    });
  }
}
