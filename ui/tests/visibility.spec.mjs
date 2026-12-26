// The visibility invariant over the order screen (`./visibility.mjs`): add lines, send, take
// payment, on each device class the till ships for, with a short bill and a long one.
//
// The size decides the class here, as on a device the store has published no class for
// (`src/lib/device-class.ts`): 390 px is a phone, 820 px a tablet, 1366 px a terminal, and the
// root's `data-device-class` says so.

import { expect, test } from "@playwright/test";

import { startEdge } from "./edge.mjs";
import { expectDialogsInView, expectResultInView, tapInView } from "./visibility.mjs";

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

/** What shows a line was added or changed: the line, or the bar that counts the bill (ADR-0312). */
const LINE_SHOWN = ['[data-outcome="line-added"]', '[data-outcome="bill-bar"]'];

for (const device of DEVICES) {
  for (const lines of LINES) {
    const known = KNOWN[`${device.name} ${lines}`];
    test(`a tap's result is on screen: ${device.name} ${device.width}x${device.height}, ${lines} lines`, async ({ browser }) => {
      test.fail(known !== undefined, known);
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
        // No class is published for this device, so the root's class is the one the width implies.
        await expect(page.locator("html")).toHaveAttribute("data-device-class", device.name);
        // The first dish on the menu asks no question, so each tap is one line (`addItem` in the
        // replay suite does the same).
        for (let line = 0; line < lines; line += 1) {
          await tapInView(page, "onItem", LINE_SHOWN);
        }
        // Where the bill is a bar, open it: the sheet's footer must still hold Send and Take
        // payment, however long the bill (step 0.5), and the newest line must be in view.
        const bar = page.locator('[data-outcome="bill-bar"]');
        if (await bar.isVisible()) {
          await bar.click();
          await expectResultInView(page, LINE_SHOWN.slice(0, 1), "the opened bill");
        }
        await tapInView(page, "fireOrder", ['[data-outcome="line-fired"]', '[data-outcome="bill-bar"]']);
        await tapInView(page, "takePayment", ['[data-step="setTender"]'], "first");
        await expectDialogsInView(page);
      } finally {
        await context.close();
        await edge.stop();
      }
    });
  }
}
