// The component gallery, photographed (`src/kit/gallery/Gallery.tsx`, ADR-0320 decision 9): each
// specimen on each device class the till ships for, in each theme, compared with its baseline
// committed in `kit-baselines/` (ADR-0329; `playwright.kit.config.mjs` says how they are taken).
//
// The width and the root's `data-device-class` both name the class, so a specimen is drawn the same
// whether its variants read the width or the attribute.

import { existsSync, readFileSync, readdirSync, rmSync } from "node:fs";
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

/** The longest string in each of the till's catalogues, as `src/kit/gallery/fixtures.ts` finds it. */
function longestLabels() {
  return ["en", "vi", "ja"].map((language) => {
    const catalogue = JSON.parse(readFileSync(new URL(`../src/i18n/${language}.json`, import.meta.url), "utf8"));
    return Object.values(catalogue).reduce((longest, text) => (text.length > longest.length ? text : longest), "");
  });
}

// ADR-0334 decision 6: a package's button says a package's words, from any country in any language,
// so its label wraps and the button grows; no word is cut. Held with the longest string of every
// catalogue at the narrowest device class, the phone.
test("a package button's longest label wraps and is never cut, on a phone", async ({ browser }) => {
  const phone = DEVICES[0];
  const context = await browser.newContext({ viewport: { width: phone.width, height: phone.height }, hasTouch: true });
  const page = await context.newPage();
  try {
    await page.goto(`/__kit?class=${phone.name}&theme=light`);
    const specimen = page.locator('[data-specimen="PackageButton/longest-labels"]');
    await expect(specimen).toBeVisible();
    const buttons = specimen.locator("button[data-action-id]");
    const labels = longestLabels();
    await expect(buttons).toHaveCount(labels.length + 1);
    const box = await specimen.boundingBox();
    for (const [index, label] of labels.entries()) {
      const button = buttons.nth(index);
      await expect(button).toHaveText(label);
      const drawn = await button.evaluate((element) => {
        const style = getComputedStyle(element);
        return {
          overflows: element.scrollWidth > element.clientWidth || element.scrollHeight > element.clientHeight,
          whiteSpace: style.whiteSpace,
          textOverflow: style.textOverflow,
          lineHeight: Number.parseFloat(style.lineHeight),
          height: element.getBoundingClientRect().height,
          right: element.getBoundingClientRect().right,
        };
      });
      expect(drawn.overflows, `label ${index} is cut`).toBe(false);
      expect(drawn.whiteSpace).not.toBe("nowrap");
      expect(drawn.textOverflow).not.toBe("ellipsis");
      expect(drawn.height, `label ${index} did not wrap`).toBeGreaterThan(drawn.lineHeight * 2);
      expect(drawn.right).toBeLessThanOrEqual((box?.x ?? 0) + (box?.width ?? 0));
    }
    // A variant this release does not know draws as `secondary`, the kit's bordered button.
    await expect(buttons.nth(labels.length)).toHaveClass(/\bborder-line\b/);
  } finally {
    await context.close();
  }
});
