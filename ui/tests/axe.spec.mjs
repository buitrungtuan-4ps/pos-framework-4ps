// Every screen of the till as drawn, under axe-core's WCAG rules and two checks of our own (ADR-0383,
// `packages/shared/a11y/checks.mjs`): one walk opens each screen once, on a terminal, in both themes.
//
// Any fault fails. There is no baseline: a fault is fixed, or a rule that is wrong here is switched off
// by name in `checks.mjs` with its reason. It does not show that a screen can be used with a screen
// reader or a keyboard; a person still checks that. The page that claims a box (`/claim`) is not walked.

import { expect, test } from "@playwright/test";

import { faults, watchClicks } from "../../packages/shared/a11y/checks.mjs";
import { SCREEN_IDS } from "../src/state/screens.ts";
import { AXE, walkOf } from "./axe.mjs";
import { startEdge } from "./edge.mjs";
import { becomeAKiosk } from "./kiosk-device.mjs";

const PLANTED = new URL("../../packages/shared/a11y/planted-faults.html", import.meta.url).href;

test.use({ viewport: { width: 1366, height: 768 } });

test("each planted fault is named, and nothing else is", async ({ page }) => {
  await watchClicks(page);
  await page.goto(PLANTED);
  const found = (await faults(page, AXE)).map(({ rule, target }) => `${rule} ${target}`);
  expect(found.sort()).toEqual([
    "aria-valid-attr-value #aria-valid-attr-value",
    "button-name #button-name",
    "click-on-no-control #click-on-no-control",
    "click-on-no-control #click-on-no-control-delegated",
    "color-contrast #color-contrast",
    "label #label",
    "label-content-name-mismatch #label-content-name-mismatch",
    "scroll-area-out-of-reach #scroll-area-out-of-reach",
    "target-size #target-size",
  ]);
  const contrast = await faults(page, AXE, { contrastOnly: true });
  expect(contrast.map(({ target }) => target)).toEqual(["#color-contrast"]);
});

async function pairAndSignIn(page, edge, walk) {
  await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
  await walk?.check("pair", "#pair-submit");
  await page.locator("#pair-submit").click();
  await page.locator("#signin-code").waitFor();
  await walk?.check("signIn", "#signin-code");
  await page.locator("#signin-code").fill(edge.staffCode);
  await page.locator("#signin-pin").fill(edge.staffPin);
  await page.locator('[data-step="submit"]').click();
  await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
}

/** Opens `path` afresh, and waits until the store is loaded: what is drawn before is replaced. */
async function open(page, edge, path) {
  await page.goto(`${edge.baseURL}${path}`);
  await expect(page.locator('main[data-store="loaded"]')).toHaveCount(1);
}

test("no screen of the till has a fault axe-core or our own checks can name", async ({ page }) => {
  const edge = await startEdge();
  try {
    const walk = await walkOf(page);
    await pairAndSignIn(page, edge, walk);
    await walk.check("floor", '[data-step="onCard"]');
    await page.locator('[data-outcome="device-menu-button"]').click();
    await walk.check("the device menu", "#device-menu");
    await page.locator('[data-outcome="device-menu-button"]').click();

    await walk.tap("onCard");
    await walk.check("the guest count", '[data-outcome="guest-pad"]');
    await walk.tap("seatWithGuests");
    await walk.tap("onItem");
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();
    await page.locator("#menu-search").fill("margherita");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
    await walk.tap("onItem");
    await walk.check("an item's choices", '[data-step="chooseModifier"]');
    await walk.tap("chooseModifier");
    await walk.tap("confirmItem");
    await page.locator("#menu-search").fill("");
    await walk.check("tableOrder", '[data-step="takePayment"]:enabled');

    await walk.tap("fireOrder");
    await expect(page.locator('[data-outcome="line-fired"]').first()).toBeVisible();
    await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
    await walk.tap("takePayment");
    await walk.check("tablePay", '[data-step="payExact"]:enabled');

    // By the status bar's links, as an operator moves: a reload empties what the boards draw.
    await page.locator('a[href="/kds"]').first().click();
    await walk.check("kds", '[data-outcome="ticket-waiting"]');
    await page.locator('a[href="/expo"]').first().click();
    await walk.check("expo", "main h1");

    await open(page, edge, "/counter");
    await walk.tap("newOrder");
    await walk.tap("onItem");
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();
    await expect(page).toHaveURL(/\/order\//);
    await walk.check("counterOrder", '[data-step="fireOrder"]:enabled');
    await page.locator('a[href="/counter"]').first().click();
    await walk.check("counter", '[data-step="newOrder"]');

    for (const [screen, path] of [
      ["guests", "/guests"],
      ["tabs", "/tabs"],
      ["today", "/today"],
      ["records", "/records"],
      ["shift", "/shift"],
      ["devices", "/devices"],
      ["setup", "/setup"],
    ]) {
      await open(page, edge, path);
      await walk.check(screen, "main h1");
    }
    // The demonstration package adds no screen of its own, so this one draws the notice that says so.
    await open(page, edge, "/screen/not-in-this-version");
    await walk.check("versionScreen", "main p");
    const seen = walk.end();
    expect(SCREEN_IDS.filter((id) => !seen.includes(id)), "screens the walk does not open").toEqual([]);
  } finally {
    await edge.stop();
  }
});

test("no screen of the kiosk has a fault axe-core or our own checks can name", async ({ page }) => {
  const edge = await startEdge("kiosk");
  try {
    const walk = await walkOf(page);
    await pairAndSignIn(page, edge);
    await becomeAKiosk(page);
    await walk.tap("kioskItem");
    await walk.check("the kiosk", '[data-outcome="kiosk-line"]');
    await walk.tap("kioskExit");
    await walk.check("leaving the kiosk", "#kiosk-exit-code");
    await page.reload();
    await walk.tap("kioskItem");
    await walk.tap("kioskSend");
    await walk.check("a kiosk's order sent", '[data-outcome="kiosk-done"]');
    walk.end();
  } finally {
    await edge.stop();
  }
});
