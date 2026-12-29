// How a device paired to the `kiosk` profile becomes its kiosk, for the kiosk's own replay and the
// step gate's.

import { expect } from "@playwright/test";

/** With a manager signed in: opens a shift unless told not to, binds this device to the kiosk terminal and signs out. */
export async function becomeAKiosk(page, { shift = true } = {}) {
  if (shift) {
    await page.locator('a[href="/shift"]').first().click();
    await page.locator("#float").fill("100000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
  }
  await page.locator('a[href="/devices"]').first().click();
  const card = page.locator('[data-outcome="till"]');
  await card.locator("button[aria-pressed]").filter({ hasText: "Kiosk" }).click();
  await card.getByRole("button", { name: "Bind this device to Kiosk" }).click();
  await expect(card.locator('[data-outcome="till-status"]')).toHaveText("This device is Kiosk.");
  await page.getByRole("button", { name: "Sign out" }).click();
  // Signed out, a till on a kiosk goes to the kiosk's own screen by itself.
  await expect(page).toHaveURL(/\/kiosk$/);
  await expect(page.locator('[data-outcome="kiosk-menu"]')).toBeVisible();
}
