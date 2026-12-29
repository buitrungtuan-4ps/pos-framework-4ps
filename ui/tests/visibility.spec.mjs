// The visibility invariant over the order screen (`./visibility.mjs`): add lines, send, take
// payment, on each device class the till ships for, with a short bill and a long one. On the pay
// screen the amount owed and Take cash stay on screen with the bill's every line open for a split
// by item (ADR-0337), and on a terminal the cash keys do too.
//
// The size decides the class here, as on a device the store has published no class for
// (`src/lib/device-class.ts`): 390 px is a phone, 820 px a tablet, 1366 px a terminal, and the
// root's `data-device-class` says so.

import { expect, test } from "@playwright/test";

import { startEdge } from "./edge.mjs";
import { expectDialogsInView, expectReachable, expectResultInView, tapInView } from "./visibility.mjs";

const DEVICES = [
  { name: "phone", width: 390, height: 844 },
  { name: "tablet", width: 820, height: 1180 },
  { name: "terminal", width: 1366, height: 768 },
];

/** The bill lengths: what a table of two orders, and what a long table's bill runs to. */
const LINES = [3, 30];

/**
 * Cases that fail today, each with the step of the migration plan that fixes it. `test.fail()`
 * keeps them running: one that starts passing turns red until its mark is taken off here. Keyed
 * `"<device> <lines>"`. Empty since step 0.1b anchored the terminal's Send and Take payment.
 */
const KNOWN = {};

/**
 * The `index`th dish of the large menu (`POS_DEMO_PROFILE=large-menu`), each one different: a repeat
 * tap raises the line it repeats (ADR-0321 decision 6), so a long bill takes as many dishes.
 */
const CATEGORIES = ["Pizza", "Pasta", "Salad", "Starters", "Mains", "Desserts", "Drinks", "Wine"];
const dish = (index) => `${CATEGORIES[index % CATEGORIES.length]} ${Math.floor(index / CATEGORIES.length) + 1}`;

/** What shows a line was added or changed: the line, or the bar that counts the bill (ADR-0312). */
const LINE_SHOWN = ['[data-outcome="line-added"]', '[data-outcome="bill-bar"]'];

/**
 * What the pay screen keeps on screen however far its panes scroll (ADR-0337 decision 2): the amount
 * owed, pinned at the head, and Take cash at the foot; on a terminal, where the tenders are a pane of
 * their own, the cash keys too.
 */
async function expectPayPinned(page, device, when) {
  await expectReachable(page.locator('[data-outcome="amount-due"]'), `the amount owed ${when}`);
  await expectReachable(page.locator('[data-step="payCash"]'), `Take cash ${when}`);
  if (device.name === "terminal") {
    await expectReachable(page.locator('[data-step="payExact"]'), `Exact ${when}`);
  }
}

for (const device of DEVICES) {
  for (const lines of LINES) {
    const known = KNOWN[`${device.name} ${lines}`];
    test(`a tap's result is on screen: ${device.name} ${device.width}x${device.height}, ${lines} lines`, async ({ browser }) => {
      test.fail(known !== undefined, known);
      const edge = await startEdge("large-menu");
      const context = await browser.newContext({ viewport: { width: device.width, height: device.height }, hasTouch: true });
      const page = await context.newPage();
      try {
        await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
        await page.locator("#pair-submit").click();
        await page.locator("#signin-code").fill(edge.staffCode);
        await page.locator("#signin-pin").fill(edge.staffPin);
        await tapInView(page, "submit", ['[data-outcome="floor"]']);
        await tapInView(page, "onCard", ['[data-outcome="guest-pad"]']);
        await tapInView(page, "seatWithGuests", ['[data-outcome="order-open"]']);
        // No class is published for this device, so the root's class is the one the width implies.
        await expect(page.locator("html")).toHaveAttribute("data-device-class", device.name);
        // Found by name, which is typing, not a tap; no dish on the large menu asks a question.
        for (let line = 0; line < lines; line += 1) {
          await page.locator("#menu-search").fill(dish(line));
          await tapInView(page, "onItem", LINE_SHOWN);
        }
        // The first dish again raises its line, the bill's first, rather than adding one, and that
        // line is the one brought into view (ADR-0321 decisions 3 and 6).
        await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
        await page.locator("#menu-search").fill(dish(0));
        await tapInView(page, "onItem", LINE_SHOWN);
        await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(lines);
        await expect(page.locator('[data-changed] [data-outcome="line-quantity"]')).toHaveText("2");
        await page.locator("#menu-search").fill("");
        // Where the bill is a bar, open it: the sheet's footer must still hold Send and Take
        // payment, however long the bill (step 0.5), and the newest line must be in view.
        const bar = page.locator('[data-outcome="bill-bar"]');
        if (await bar.isVisible()) {
          await bar.click();
          await expectResultInView(page, LINE_SHOWN.slice(0, 1), "the opened bill");
        }
        await tapInView(page, "fireOrder", ['[data-outcome="line-fired"]', '[data-outcome="bill-bar"]']);
        await tapInView(page, "takePayment", ['[data-step="payExact"]'], "first");
        await expectDialogsInView(page);
        await expectPayPinned(page, device, "on the pay screen");
        // Every line open for picking, scrolled to the last: only the panes move.
        await tapInView(page, "splitByItem", ['[data-step="pickLine"]'], "first");
        await page.locator('[data-step="pickLine"]').last().scrollIntoViewIfNeeded();
        await expectPayPinned(page, device, "with the bill's last line in view for a split");
      } finally {
        await context.close();
        await edge.stop();
      }
    });
  }
}

/** Whether whatever is drawn at the centre of `locator` belongs to an open modal dialog. */
function underDialog(locator) {
  return locator.evaluate((element) => {
    const box = element.getBoundingClientRect();
    const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    return top !== null && top.closest("dialog[open]") !== null && !element.closest("dialog[open]");
  });
}

// The item chooser is a sheet over the whole screen on every class, a terminal included (ADR-0321
// decision 2): open, it is wholly on screen, Send and Take payment under it cannot be pressed, and
// Add, pressed short, points at the slot still empty, on screen.
for (const device of DEVICES) {
  test(`the chooser covers the screen: ${device.name} ${device.width}x${device.height}`, async ({ browser }) => {
    const edge = await startEdge();
    const context = await browser.newContext({ viewport: { width: device.width, height: device.height }, hasTouch: true });
    const page = await context.newPage();
    try {
      await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
      await page.locator("#pair-submit").click();
      await page.locator("#signin-code").fill(edge.staffCode);
      await page.locator("#signin-pin").fill(edge.staffPin);
      await tapInView(page, "submit", ['[data-outcome="floor"]']);
      await tapInView(page, "onCard", ['[data-outcome="guest-pad"]']);
      await tapInView(page, "seatWithGuests", ['[data-outcome="order-open"]']);
      await tapInView(page, "onItem", LINE_SHOWN);

      // The demo's lunch set: a main and a drink, each slot required.
      await page.locator("#menu-search").fill("lunch");
      await tapInView(page, "onItem", ['[data-outcome="combo-sheet"]']);
      for (const step of ["fireOrder", "takePayment"]) {
        const under = page.locator(`[data-step="${step}"]`).filter({ visible: true }).first();
        await expect(under, `\`${step}\` is drawn under the chooser`).toHaveCount(1);
        expect(await underDialog(under), `\`${step}\` can be pressed while the chooser is open`).toBe(true);
      }

      await tapInView(page, "confirmItem", ["[data-choice-gap]"]);
      await expect(page.locator("[data-choice-gap]")).toBeFocused();
      await expect(page.locator('[data-outcome="choice-gap"]')).toBeVisible();

      const dish = (name) => page.locator('[data-step="chooseModifier"]', { hasText: name });
      for (const name of ["Fried rice", "Lime soda"]) {
        await expectReachable(dish(name), name);
        await dish(name).click();
      }
      await tapInView(page, "confirmItem", LINE_SHOWN);
      await expect(page.locator("dialog[open]")).toHaveCount(0);
    } finally {
      await context.close();
      await edge.stop();
    }
  });
}

// A phone at the device's largest text, in the language with the longest figure label (Japanese):
// the status bar is one row, an option's price is on one line and the amount owed's label is not
// squeezed. Each used to break a word or an amount rather than wrap whole.
test("a phone in Japanese at the largest text breaks no amount and keeps its bar to one row", async ({ browser }) => {
  const edge = await startEdge();
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true });
  await context.addInitScript(() => {
    localStorage.setItem("pos.locale", "ja");
    localStorage.setItem("pos.text_scale", "largest");
  });
  const page = await context.newPage();
  // How many lines an element's own text runs to.
  const lines = (locator) =>
    locator.evaluate((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      return new Set([...range.getClientRects()].map((line) => Math.round(line.bottom))).size;
    });
  const touch = 48;
  try {
    await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
    await page.locator("#pair-submit").click();
    await page.locator("#signin-code").fill(edge.staffCode);
    await page.locator("#signin-pin").fill(edge.staffPin);
    await tapInView(page, "submit", ['[data-outcome="floor"]']);
    await expect(page.locator("html")).toHaveAttribute("data-text-scale", "largest");
    await expect(page.locator("html")).toHaveAttribute("lang", "ja");
    await expect(page.locator("[data-link]")).toHaveAttribute("data-link", "open");
    const bar = await page.locator("header:has([data-link])").boundingBox();
    expect.soft(bar.height, "the status bar is one row").toBeLessThan(touch * 1.5);

    await tapInView(page, "onCard", ['[data-outcome="guest-pad"]']);
    await tapInView(page, "seatWithGuests", ['[data-outcome="order-open"]']);
    await page.locator("#menu-search").fill("margherita");
    await tapInView(page, "onItem", ['[data-step="chooseModifier"]'], "first");
    const price = page.locator('[data-step="chooseModifier"] > span', { hasText: "40,000" });
    expect.soft(await lines(price), "the option's price").toBe(1);
    await page.locator('[data-step="chooseModifier"]').first().click();
    await tapInView(page, "confirmItem", LINE_SHOWN);

    await tapInView(page, "fireOrder", ['[data-outcome="line-fired"]', '[data-outcome="bill-bar"]']);
    await tapInView(page, "takePayment", ['[data-outcome="amount-due"]']);
    await expect(page.locator('[data-outcome="amount-due"]')).toBeVisible();
    expect.soft(await lines(page.getByText("お支払い金額", { exact: true })), "the amount's label").toBe(1);
  } finally {
    await context.close();
    await edge.stop();
  }
});
