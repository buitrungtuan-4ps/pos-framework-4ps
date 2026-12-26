// The visibility invariant (`docs/ui-ux.md` §8, "No silent tap"): a helper the replays call around
// a tap, keyed on the `data-step` and `data-outcome` marks `scripts/step-tasks.mjs` already gates.
//
// 1. Before the tap, the element carrying the step's `data-step` is fully inside the viewport, on
//    top at its centre, and not inert.
// 2. After the tap, the result — the declared outcome, or the element marked `data-changed` —
//    intersects the viewport.
// 3. Any open modal dialog is fully inside the viewport.
//
// Measured, never scrolled to: Playwright's own `click` scrolls its target into view first, which
// is exactly the help an operator's thumb does not get. So the box is read before the click, and the
// click is the ordinary one once the box has passed.

import { expect } from "@playwright/test";

/** How long a placement may take to settle. A frame or two in practice; this is the ceiling. */
const SETTLE_MS = 2_000;

/** Where `locator`'s box sits against the viewport, read in the page in one go. */
function placement(locator) {
  return locator.evaluate((element) => {
    const box = element.getBoundingClientRect();
    // The visual viewport where it is shorter: a soft keyboard that covers the page shrinks only it.
    const visual = window.visualViewport;
    const width = Math.min(document.documentElement.clientWidth, visual?.width ?? Infinity);
    const height = Math.min(document.documentElement.clientHeight, visual?.height ?? Infinity);
    const centre = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    return {
      box: { top: Math.round(box.top), bottom: Math.round(box.bottom), left: Math.round(box.left), right: Math.round(box.right) },
      viewport: { width, height },
      inside: box.top >= 0 && box.left >= 0 && box.bottom <= height + 0.5 && box.right <= width + 0.5,
      intersects: box.bottom > 0 && box.right > 0 && box.top < height && box.left < width && box.height > 0,
      onTop: centre !== null && (centre === element || element.contains(centre)),
      inert: element.closest("[inert]") !== null,
    };
  });
}

/**
 * `locator`'s placement once `holds` is true of it, or as it stands after a short settle: a screen
 * still drawing (a route's first paint, a total arriving) is read again rather than judged mid-way.
 */
async function settled(locator, holds) {
  let seen;
  await expect
    .poll(async () => {
      seen = await placement(locator);
      return holds(seen);
    }, { timeout: SETTLE_MS })
    .toBe(true)
    .catch(() => {});
  return seen;
}

/** Rule 1: `locator` is fully on screen, uncovered and live, before anything scrolls it there. */
export async function expectReachable(locator, what) {
  await expect(locator, `${what} is on the page`).toBeVisible();
  const seen = await settled(locator, (placed) => placed.inside && placed.onTop && !placed.inert);
  expect(seen.inside, `${what} is off the screen: ${JSON.stringify(seen.box)} in ${JSON.stringify(seen.viewport)}`).toBe(true);
  expect(seen.onTop, `${what} is covered by something drawn over it`).toBe(true);
  expect(seen.inert, `${what} is inert`).toBe(false);
}

/**
 * Rule 2: the result intersects the viewport — the element marked `data-changed` where there is one,
 * else the drawn match of `selectors` that `pick` names: the `last`, the newest line of a bill, or
 * the `first`, the primary action of the screen a tap opened.
 */
export async function expectResultInView(page, selectors, what, pick = "last") {
  const result = page.locator(selectors.join(", ")).filter({ visible: true });
  await expect(result.first(), `${what}: nothing drawn shows the result`).toBeVisible();
  const changed = page.locator("[data-changed]").filter({ visible: true });
  const shown = (await changed.count()) > 0 ? changed.first() : pick === "first" ? result.first() : result.last();
  const seen = await settled(shown, (placed) => placed.intersects);
  expect(seen.intersects, `${what}: the result is drawn off the screen, ${JSON.stringify(seen.box)} in ${JSON.stringify(seen.viewport)}`).toBe(true);
}

/** Rule 3: every open modal dialog is wholly on screen. */
export async function expectDialogsInView(page) {
  const dialogs = page.locator('dialog[open], [role="dialog"][aria-modal="true"]').filter({ visible: true });
  for (const dialog of await dialogs.all()) {
    const seen = await settled(dialog, (placed) => placed.inside);
    // The tap may still be closing a dialog listed a moment ago (the chooser's last Add does). Gone,
    // it is no longer open and cannot run off the screen; still shown and never measured, it fails.
    if (seen === undefined && !(await dialog.isVisible())) continue;
    expect(seen?.inside, `an open dialog runs off the screen: ${JSON.stringify(seen?.box)} in ${JSON.stringify(seen?.viewport)}`).toBe(true);
  }
}

/**
 * Taps `[data-step="<step>"]` (first match, the replay's rule) under all three rules, `outcome`
 * being the selectors any one of which shows the tap's result, and `pick` as rule 2 reads it.
 */
export async function tapInView(page, step, outcome, pick = "last") {
  const target = page.locator(`[data-step="${step}"]`).first();
  await expectReachable(target, `\`${step}\``);
  await target.click();
  await expectResultInView(page, outcome, `after \`${step}\``, pick);
  await expectDialogsInView(page);
}
