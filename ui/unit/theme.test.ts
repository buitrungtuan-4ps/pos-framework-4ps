// The device's theme (`src/lib/theme.ts`): the one chosen in the device menu is kept across a reload,
// before the first render, and a kitchen board's own dark gives it back on the way out.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const KEY = "pos.theme";
const root = document.documentElement;

/** What a reload does: a fresh module over the same storage, the root as the page brings it. */
async function reload() {
  delete root.dataset["theme"];
  vi.resetModules();
  return import("../src/lib/theme");
}

beforeEach(() => localStorage.clear());
afterEach(() => {
  localStorage.clear();
  delete root.dataset["theme"];
  document.body.replaceChildren();
});

describe("the device's theme", () => {
  it("follows the system until one is chosen, and is then kept across a reload", async () => {
    const first = await reload();
    expect(root.dataset["theme"]).toBeUndefined();
    first.chooseTheme("dark");
    expect(root.dataset["theme"]).toBe("dark");

    const again = await reload();
    expect(root.dataset["theme"]).toBe("dark");
    expect(again.drawnDark()).toBe(true);
  });

  it("follows the system where storage holds something else", async () => {
    localStorage.setItem(KEY, "sepia");
    const theme = await reload();
    expect(root.dataset["theme"]).toBeUndefined();
    expect(theme.drawnDark()).toBe(false);
  });

  it("is given back when a kitchen board, which draws dark, is left", async () => {
    const { chooseTheme } = await reload();
    // The same Solid as the modules read afresh.
    const { render } = await import("solid-js/web");
    const { useDarkTakeover } = await import("../src/lib/screen");
    chooseTheme("light");
    const dispose = render(() => (useDarkTakeover(), null), document.body);
    expect(root.dataset["theme"]).toBe("dark");
    dispose();
    expect(root.dataset["theme"]).toBe("light");
  });

  it("is what the device menu's button switches", async () => {
    await reload();
    const { render } = await import("solid-js/web");
    const { DeviceMenuButton, DeviceMenuPanel } = await import("../src/components/DeviceMenu");
    const { t } = await import("../src/i18n");
    const disposers = [render(DeviceMenuButton, document.body), render(DeviceMenuPanel, document.body)];
    const button = (name: string) => [...document.querySelectorAll("button")].find((found) => found.textContent === name);
    document.querySelector<HTMLButtonElement>('[data-outcome="device-menu-button"]')?.click();
    button(t("status.theme_dark"))?.click();
    expect(localStorage.getItem(KEY)).toBe("dark");
    button(t("status.theme_light"))?.click();
    expect(root.dataset["theme"]).toBe("light");
    disposers.forEach((dispose) => dispose());
  });
});
