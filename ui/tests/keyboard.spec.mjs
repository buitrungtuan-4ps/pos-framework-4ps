// The visibility invariant with the soft keyboard open (ADR-0321 decision 10, DS-16, DS-22).
//
// Playwright cannot open a real soft keyboard: headless Chromium has none, and a touch emulation
// does not raise one. So each case focuses the field a person types into and then takes the
// keyboard's height away from the page in one of the two ways a phone does:
//
// - **resizes-content**: a browser that honours `interactive-widget=resizes-content` shrinks the
//   layout viewport, and the visual one with it. Emulated by shrinking the page's viewport by the
//   keyboard's height (`page.setViewportSize`): to the page that is the same event.
// - **overlays-content**: a WebView that ignores the meta leaves the layout viewport whole and only
//   the visual viewport shrinks, the keyboard covering the bottom of the page. Chromium offers no
//   way to shrink the visual viewport alone at a scale of 1, so an init script puts a stand-in
//   `window.visualViewport` in front of the real one, whose height is the window's less the
//   keyboard, and fires its `resize`, as the WebView would. That is the path `lib/frame-block.ts`
//   answers with `--frame-block`, and the case checks that the frame took it.
//
// Then the invariant's three rules (`./visibility.mjs`), which measure against the visual viewport,
// hold for the tap that follows: the field's own action is above the keys, and its result is shown.
// The guest page has no text field yet (search arrives in step 5.3), so only its meta is checked.

import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

import { startEdge } from "./edge.mjs";
import { tapInView } from "./visibility.mjs";

/** A phone in portrait, and the height of its soft keyboard there (a numeric or text layout). */
const PHONE = { width: 390, height: 844 };
const KEYBOARD_PX = 336;

const MODES = ["resizes-content", "overlays-content"];

/**
 * Cases that fail today, with the step that fixes them, under `test.fail()` as in
 * `visibility.spec.mjs`. Keyed `"<flow> <mode>"`.
 */
const KNOWN = {
  "order note resizes-content":
    "with the keyboard and the note field open, the menu's first row runs past the 508 px left above the keys (465 to 531 px), so the document must scroll to reach it; step 2.3's bounded frame makes the menu a scroll region between the pinned rows",
  "order note overlays-content":
    "the same first row runs under the keys; and the phone's bill bar is `fixed` to the layout viewport, which the keyboard covers, until step 2.3 puts it in the frame's last row",
};

/** Stands in for `window.visualViewport`, so a test can cover the page's bottom as a keyboard does. */
function standInVisualViewport() {
  const viewport = new EventTarget();
  let covered = 0;
  Object.defineProperties(viewport, {
    width: { get: () => window.innerWidth },
    height: { get: () => window.innerHeight - covered },
    scale: { get: () => 1 },
    offsetTop: { get: () => 0 },
    offsetLeft: { get: () => 0 },
    pageTop: { get: () => window.scrollY },
    pageLeft: { get: () => window.scrollX },
  });
  Object.defineProperty(window, "visualViewport", { configurable: true, get: () => viewport });
  window.__keyboard = (px) => {
    covered = px;
    viewport.dispatchEvent(new Event("resize"));
  };
}

/** Opens the keyboard over `page` in `mode`, once the field it types into has focus. */
async function openKeyboard(page, mode) {
  if (mode === "resizes-content") {
    await page.setViewportSize({ width: PHONE.width, height: PHONE.height - KEYBOARD_PX });
    return;
  }
  await page.evaluate((px) => window.__keyboard(px), KEYBOARD_PX);
  const frame = PHONE.height - KEYBOARD_PX;
  await expect
    .poll(() => page.evaluate(() => document.documentElement.style.getPropertyValue("--frame-block")))
    .toBe(`${frame}px`);
  expect(await page.locator("#root").evaluate((root) => root.getBoundingClientRect().height)).toBe(frame);
}

/** A paired phone on the sign-in screen, against its own edge, with the keyboard able to open. */
async function phone(browser, mode) {
  const edge = await startEdge();
  const context = await browser.newContext({ viewport: PHONE, hasTouch: true, isMobile: true });
  if (mode === "overlays-content") {
    await context.addInitScript(standInVisualViewport);
  }
  const page = await context.newPage();
  await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
  await page.locator("#pair-submit").click();
  return {
    edge,
    page,
    close: async () => {
      await context.close();
      await edge.stop();
    },
  };
}

test("both pages ask the browser to resize the content for the soft keyboard", () => {
  for (const file of ["../index.html", "../../guest/index.html"]) {
    const html = readFileSync(new URL(file, import.meta.url), "utf8");
    expect(html, file).toMatch(/name="viewport"[\s\S]*?interactive-widget=resizes-content/);
  }
});

for (const mode of MODES) {
  test(`keyboard open (${mode}): the PIN's Sign in is above the keys`, async ({ browser }) => {
    test.fail(KNOWN[`sign-in pin ${mode}`] !== undefined, KNOWN[`sign-in pin ${mode}`]);
    const { edge, page, close } = await phone(browser, mode);
    try {
      await page.locator("#signin-code").fill(edge.staffCode);
      await page.locator("#signin-pin").focus();
      await openKeyboard(page, mode);
      await page.locator("#signin-pin").fill(edge.staffPin);
      await tapInView(page, "submit", ['[data-outcome="floor"]']);
    } finally {
      await close();
    }
  });

  test(`keyboard open (${mode}): a dish added with a note is shown`, async ({ browser }) => {
    const known = KNOWN[`order note ${mode}`];
    test.fail(known !== undefined, known);
    const { edge, page, close } = await phone(browser, mode);
    try {
      await page.locator("#signin-code").fill(edge.staffCode);
      await page.locator("#signin-pin").fill(edge.staffPin);
      await tapInView(page, "submit", ['[data-outcome="floor"]']);
      await tapInView(page, "onCard", ['[data-outcome="guest-pad"]']);
      await tapInView(page, "seatWithGuests", ['[data-outcome="order-open"]']);
      // Opening the note (step 0.6) puts the cursor in its field, which is what raises the keyboard.
      await tapInView(page, "openNote", ["#line-note"], "first");
      await expect(page.locator("#line-note")).toBeFocused();
      await openKeyboard(page, mode);
      await page.locator("#line-note").fill("no onion");
      await tapInView(page, "onItem", ['[data-outcome="line-added"]', '[data-outcome="bill-bar"]']);
    } finally {
      await close();
    }
  });
}
