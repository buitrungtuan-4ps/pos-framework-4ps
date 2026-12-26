// The component gallery, photographed (`src/kit/gallery/Gallery.tsx`, ADR-0320 decision 9): each
// specimen on each device class the till ships for, in each theme, compared with its baseline
// (`playwright.kit.config.mjs` says where baselines are kept, and why only locally for now).
//
// The width and the root's `data-device-class` both name the class, so a specimen is drawn the same
// whether its variants read the width or the attribute.

import { expect, test } from "@playwright/test";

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
        for (const name of names) {
          const specimen = page.locator(`[data-specimen="${name}"]`);
          await specimen.scrollIntoViewIfNeeded();
          await expect(specimen).toHaveScreenshot(`${name.replace("/", "--")}--${device.name}--${theme}.png`);
        }
      } finally {
        await context.close();
      }
    });
  }
}
