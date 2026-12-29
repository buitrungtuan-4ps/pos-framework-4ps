// The kiosk's replay (ADR-0224 decisions 4 to 6), against `examples/minimal-edge` on the `kiosk`
// profile: a terminal named `Kiosk` of class `DEVICE_CLASS_KIOSK`, and the kiosk's own staff record.
// A manager binds this device to it and signs out; the till then signs in as the kiosk by itself,
// a guest orders and sends the order to be paid at the counter, and the manager leaves the kiosk
// with their code and PIN. Demo data only.

import { expect, test as base } from "@playwright/test";

import { startEdge } from "./edge.mjs";
import { becomeAKiosk } from "./kiosk-device.mjs";
import { watchPolicy } from "./policy.mjs";

const test = base.extend({
  page: async ({ page }, use) => {
    const nothingRefused = watchPolicy(page);
    await use(page);
    nothingRefused();
  },
});

async function signIn(page, edge) {
  await page.locator("#signin-code").fill(edge.staffCode);
  await page.locator("#signin-pin").fill(edge.staffPin);
  await page.locator('[data-step="submit"]').click();
  await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
}

/** Pairs, signs the demo manager in, opens a shift and binds this device to the kiosk terminal. */
async function aKiosk(page, edge, { shift = true } = {}) {
  await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
  await page.locator("#pair-submit").click();
  await expect(page).toHaveURL(/\/signin$/);
  await signIn(page, edge);
  await becomeAKiosk(page, { shift });
}

/** The figure an element shows, as a number. */
const digits = async (locator) => Number((await locator.innerText()).replace(/\D/g, ""));

test("a kiosk signs in as itself, sends a guest's order to the counter, and a manager leaves it with a PIN", async ({
  page,
}) => {
  const edge = await startEdge("kiosk");
  try {
    await aKiosk(page, edge);
    await expect(page).toHaveURL(/\/kiosk$/);

    // The guest rings two of one dish and one of another, and takes one back.
    const items = page.locator('[data-step="kioskItem"]');
    await items.first().click();
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);
    await items.first().click();
    await expect(page.locator('[data-outcome="kiosk-line"]').first()).toContainText("2 ×");
    await items.nth(1).click();
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(2);
    await page.getByRole("button", { name: /^One fewer / }).last().click();
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);

    await page.locator('[data-step="kioskSend"]').click();
    await expect(page.locator('[data-outcome="kiosk-done"]')).toBeVisible();
    await expect(page.locator('[data-outcome="kiosk-number"]')).toHaveText(/^\d+$/);
    await page.getByRole("button", { name: "New order" }).click();
    await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();

    // A wrong PIN keeps the kiosk; the manager's own leaves it for the till.
    await page.locator('[data-step="kioskExit"]').click();
    // Typed on the screen's own keys, since a kiosk seldom has a keyboard.
    const type = async (field, text) => {
      await page.locator(`#kiosk-exit-${field}`).click();
      for (const key of text) {
        await page.locator("#kiosk-exit-pad").getByRole("button", { name: key, exact: true }).click();
      }
      await expect(page.locator(`#kiosk-exit-${field}`)).toHaveValue(text);
    };
    await type("code", edge.staffCode);
    await type("pin", "0000");
    await page.locator('[data-step="kioskExitSubmit"]').click();
    await expect(page.getByRole("alert")).toHaveText("That code or PIN is not right.");
    await type("pin", edge.staffPin);
    await page.locator('[data-step="kioskExitSubmit"]').click();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a kiosk order nobody touches is given up with the store's own reason, and the kiosk starts over", async ({
  page,
}) => {
  const edge = await startEdge("kiosk");
  try {
    await page.clock.install();
    await aKiosk(page, edge);
    await page.locator('[data-step="kioskItem"]').first().click();
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);
    // Touched before the wait is up, the order stays; untouched for the store's two minutes, it goes.
    await page.clock.runFor(100_000);
    await page.getByRole("heading", { name: "Your order" }).click();
    await page.clock.runFor(100_000);
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);
    // Asked first, and kept by a tap; asked again and not answered, it goes.
    const asked = page.locator('[data-outcome="kiosk-still-there"]');
    await expect(asked).toHaveCount(0);
    await page.clock.runFor(21_000);
    await expect(asked).toContainText("Are you still there?");
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);
    await page.locator('[data-step="kioskKeep"]').click();
    await expect(asked).toHaveCount(0);
    await page.clock.runFor(121_000);
    await expect(asked).toBeVisible();
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);
    await page.clock.runFor(21_000);
    await expect(asked).toHaveCount(0);
    await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(0);
    await expect(page.getByText("Tap a dish to start your order.")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a kiosk with no shift open says it is not taking orders", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    await aKiosk(page, edge, { shift: false });
    await page.locator('[data-step="kioskItem"]').first().click();
    await expect(page.locator('[data-outcome="kiosk-closed"]')).toHaveText(
      "This kiosk is not taking orders right now. Please order at the counter.",
    );
  } finally {
    await edge.stop();
  }
});

test("a guest pays their own order by card at the kiosk, and an unknown card sends them to staff", async ({
  page,
}) => {
  // ADR-0230 decision 7: the kiosk takes a card through the terminal for the whole of its own bill.
  const edge = await startEdge("kiosk", { POS_DEMO_CARD: "CAPTURED,UNKNOWN" });
  try {
    await aKiosk(page, edge);
    for (const outcome of ["kiosk-paid", "unknown"]) {
      await page.locator('[data-step="kioskItem"]').first().click();
      await expect(page.locator('[data-outcome="kiosk-line"]')).toHaveCount(1);
      await page.locator('[data-step="kioskSend"]').click();
      await expect(page.locator('[data-outcome="kiosk-done"]')).toBeVisible();
      await page.locator('[data-step="kioskCard"]').click();
      if (outcome === "kiosk-paid") {
        await expect(page.locator('[data-outcome="kiosk-paid"]')).toBeVisible();
      } else {
        await expect(page.locator('[data-outcome="kiosk-done"]')).toContainText(
          "We could not confirm your card. Please see a member of staff.",
        );
        await expect(page.locator('[data-step="kioskCard"]')).toHaveCount(0);
      }
      await page.getByRole("button", { name: "New order" }).click();
      await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();
    }
  } finally {
    await edge.stop();
  }
});

test("a kiosk whose sign-in lapsed signs in again on the next tap, and quick taps share one order", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    await aKiosk(page, edge);
    // What the idle window does to an untouched kiosk: nobody is signed in on this device.
    const lapsed = await page.evaluate(async () => {
      const token = localStorage.getItem("pos-edge.device-token");
      return (await fetch("/api/session/sign-out", { method: "POST", headers: { authorization: `Bearer ${token}` } })).ok;
    });
    expect(lapsed).toBe(true);
    let opened = 0;
    page.on("response", (response) => {
      if (new URL(response.url()).pathname === "/api/orders" && response.request().method() === "POST" && response.ok()) opened += 1;
    });
    const items = page.locator('[data-step="kioskItem"]');
    // Two dishes, the second twice, before the first tap has been answered.
    await items.evaluateAll((buttons) => [buttons[0], buttons[1], buttons[1]].forEach((button) => button.click()));
    const lines = page.locator('[data-outcome="kiosk-line"]');
    await expect(lines).toHaveCount(2);
    await expect(lines.nth(0)).toContainText("1 ×");
    await expect(lines.nth(1)).toContainText("2 ×");
    await expect(page.getByRole("alert")).toHaveCount(0);
    expect(opened).toBe(1);
  } finally {
    await edge.stop();
  }
});

test("a kiosk that starts before its store server says so and comes up by itself, and the staff form closes untouched", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    await page.clock.install();
    await aKiosk(page, edge);
    await page.route("**/api/menu", (route) => route.fulfill({ status: 503, body: "" }));
    await page.reload();
    await expect(page.locator('[data-outcome="kiosk-starting"]')).toBeVisible();
    await page.unroute("**/api/menu");
    await page.clock.runFor(6_000);
    await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();

    await page.locator('[data-step="kioskExit"]').click();
    await expect(page.locator('[data-outcome="kiosk-exit"]')).toBeVisible();
    await page.clock.runFor(31_000);
    await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a kiosk shows what the edge says the order comes to, on the order, after sending it and on the card button", async ({ page }) => {
  const edge = await startEdge("kiosk", { POS_DEMO_CARD: "CAPTURED" });
  try {
    await aKiosk(page, edge);
    let due = null;
    page.on("response", async (response) => {
      if (/\/api\/orders\/[^/]+\/check$/.test(new URL(response.url()).pathname)) due = (await response.json()).total_due.amount_minor;
    });
    const total = page.locator('[data-outcome="kiosk-total"]');
    await expect(total).toHaveCount(0);
    await page.locator('[data-step="kioskItem"]').first().click();
    await expect(total).toBeVisible();
    const one = await digits(total);
    expect(one).toBe(Number(due));
    // The dish's price is before tax: what makes up the difference is named, and adds up.
    const parts = page.locator('[data-outcome="kiosk-total-part"]');
    await expect(parts).toHaveCount(2);
    expect((await digits(parts.nth(0))) + (await digits(parts.nth(1)))).toBe(one);
    // A size or a topping is no dish of its own.
    await expect(page.locator('[data-step="kioskItem"]').filter({ hasText: /Size|Extra cheese/ })).toHaveCount(0);
    await page.locator('[data-step="kioskItem"]').first().click();
    await expect.poll(() => digits(total)).toBeGreaterThan(one);
    const two = await digits(total);
    expect(two).toBe(Number(due));

    await page.locator('[data-step="kioskSend"]').click();
    await expect(page.locator('[data-outcome="kiosk-done"]')).toBeVisible();
    expect(await digits(total)).toBe(two);
    expect(await digits(page.locator('[data-step="kioskCard"]'))).toBe(two);
    await page.getByRole("button", { name: "New order" }).click();
    await expect(total).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// ADR-0355 decision 6: the kiosk takes changed tax rates by itself, and the guest sees the new total before
// paying it. The refusal and the new figure are substituted; the edge lets a kiosk take the rates.
test("a kiosk whose bill's tax rates changed shows the guest the new total, then takes their card", async ({ page }) => {
  const edge = await startEdge("kiosk", { POS_DEMO_CARD: "CAPTURED" });
  try {
    await aKiosk(page, edge);
    await page.locator('[data-step="kioskItem"]').first().click();
    await page.locator('[data-step="kioskSend"]').click();
    const card = page.locator('[data-step="kioskCard"]');
    const before = await digits(card);
    const asked = [];
    await page.route("**/api/bills/*/card", async (route) => {
      if (route.request().method() === "POST") {
        asked.push(route.request().postDataJSON().amount.amount_minor);
        if (asked.length === 1) {
          await route.fulfill({ status: 409, headers: { "pos-error-reason": "BILL_RATES_CHANGED" }, body: "the tax rates have changed" });
          return;
        }
        // A kiosk pays the whole of its bill, which at the edge has not changed.
        const body = { ...route.request().postDataJSON(), amount: { currency_code: "VND", amount_minor: before } };
        await route.continue({ postData: JSON.stringify(body) });
        return;
      }
      await route.fallback();
    });
    await page.route("**/api/bills/*/retax", async (route) => {
      const answer = await route.fetch();
      expect(answer.status()).toBe(200);
      const totals = await answer.json();
      totals.total_due.amount_minor -= 1_000;
      await route.fulfill({ json: totals });
    });
    await card.click();
    await expect.poll(() => digits(card)).toBe(before - 1_000);
    expect(asked).toEqual([before]);
    await card.click();
    await expect.poll(() => asked).toEqual([before, before - 1_000]);
    await expect(page.locator('[data-outcome="kiosk-paid"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a kiosk waits for a card that is out at the terminal, and goes back by itself once it has answered", async ({ page }) => {
  const edge = await startEdge("kiosk", { POS_DEMO_CARD: "CAPTURED" });
  try {
    await page.clock.install();
    await aKiosk(page, edge);
    await page.locator('[data-step="kioskItem"]').first().click();
    await page.locator('[data-step="kioskSend"]').click();
    let answer = () => {};
    const slow = new Promise((resolve) => {
      answer = resolve;
    });
    await page.route("**/api/bills/*/card", async (route) => {
      await slow;
      await route.continue();
    });
    await page.locator('[data-step="kioskCard"]').click();
    await page.clock.runFor(90_000);
    await expect(page.locator('[data-outcome="kiosk-done"]')).toBeVisible();
    await expect(page.getByRole("button", { name: "New order" })).toBeDisabled();
    answer();
    await expect(page.locator('[data-outcome="kiosk-paid"]')).toBeVisible();
    await page.clock.runFor(21_000);
    await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a kiosk reads its menu again while nobody is there", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    await page.clock.install();
    await aKiosk(page, edge);
    const items = page.locator('[data-step="kioskItem"]');
    await expect(items.first()).toBeEnabled();
    await page.route("**/api/menu", async (route) => {
      const menu = await (await route.fetch({ headers: { ...route.request().headers(), "if-none-match": "" } })).json();
      menu.items.find((item) => item.display_name === "Garden salad").sold_out = true;
      await route.fulfill({ json: menu });
    });
    await page.clock.runFor(61_000);
    await expect(items.filter({ hasText: "Garden salad" })).toBeDisabled();
  } finally {
    await edge.stop();
  }
});

test("a guest chooses a size and a topping at the kiosk, and the same choices share a line", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    await aKiosk(page, edge);
    const sheet = page.locator('[data-sheet="sheet"]');
    const lines = page.locator('[data-outcome="kiosk-line"]');
    const pizza = async (...choices) => {
      await page.locator('[data-step="kioskItem"]').filter({ hasText: "Margherita" }).click();
      await expect(sheet).toBeVisible();
      for (const choice of choices) await sheet.locator('[data-step="chooseModifier"]').filter({ hasText: choice }).click();
      await sheet.locator('[data-step="confirmItem"]').click();
    };
    // Without the size it needs, the sheet says so and nothing is rung.
    await pizza();
    await expect(sheet.locator('[data-outcome="choice-gap"]')).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);
    await expect(lines).toHaveCount(0);

    await pizza("30cm", "Extra cheese");
    await expect(lines).toHaveCount(1);
    await expect(lines.first().locator('[data-outcome="kiosk-choices"]')).toHaveText("Size — 30cm, Extra cheese");
    // 149,000 + 40,000 + 25,000, as the edge priced it, before tax.
    await expect(page.locator('[data-outcome="kiosk-total-part"]').first()).toContainText("214,000");
    await pizza("30cm", "Extra cheese");
    await expect(lines).toHaveCount(1);
    await expect(lines.first()).toContainText("2 ×");
    await pizza("25cm");
    await expect(lines).toHaveCount(2);
    // One more of a line is one more of it, choices and all.
    await lines.first().getByRole("button", { name: /^One more / }).click();
    await expect(lines.first()).toContainText("3 ×");
    await expect(lines.nth(1)).toContainText("1 ×");
  } finally {
    await edge.stop();
  }
});

test("a dish left half chosen gives way to the next guest, and a closed kiosk tries again by itself", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    await page.clock.install();
    await aKiosk(page, edge, { shift: false });
    const items = page.locator('[data-step="kioskItem"]');
    await items.filter({ hasText: "Margherita" }).click();
    await expect(page.locator('[data-sheet="sheet"]')).toBeVisible();
    await page.clock.runFor(121_000);
    // Asked over the half-chosen dish, which is not given up before the guest has had time to answer.
    await expect(page.locator('[data-outcome="kiosk-still-there"]')).toBeVisible();
    await expect(page.locator('[data-sheet="sheet"]')).toHaveCount(1);
    await page.clock.runFor(21_000);
    await expect(page.locator('[data-sheet="sheet"]')).toHaveCount(0);
    await items.first().click();
    await expect(page.locator('[data-outcome="kiosk-closed"]')).toBeVisible();
    await page.clock.runFor(121_000);
    await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});
