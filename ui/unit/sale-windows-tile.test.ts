// An item sold only at certain times (ADR-0292 decision 3): when the edge says it is not on sale
// now, its button says "Unavailable" and, under it, when it is sold, in the till's language. The
// window helpers are the one copy both front ends share (`packages/shared/time/weekly-windows.ts`).

import { afterEach, describe, expect, it } from "vitest";
import { render } from "solid-js/web";

import type { MenuItemResponse } from "../src/api/schemas";
import { UnavailableWords, windowWords } from "../src/components/UnavailableWords";
import { setLocale } from "../src/i18n";
import {
  daysOf,
  describeWindows,
  maskOf,
  minutesToTime,
  timeToMinutes,
} from "../../packages/shared/time/weekly-windows";

const WEEKDAYS = 0b001_1111;
const BREAKFAST = { days: WEEKDAYS, start_minute: 360, end_minute: 630 };

const item = (availability?: MenuItemResponse["availability"]) =>
  ({ menu_item_id: "01M2219ITEM000000000000000", display_name: "Breakfast pizza (demo)", available: false, availability }) as unknown as MenuItemResponse;

function drawn(of: MenuItemResponse): HTMLElement {
  const host = document.createElement("div");
  document.body.append(host);
  render(() => UnavailableWords({ item: of }), host);
  return host;
}

afterEach(() => {
  document.body.innerHTML = "";
  setLocale("en");
});

describe("the shared weekly-window helpers", () => {
  it("turn HH:MM into minutes and back, and a mask into weekdays and back", () => {
    expect(timeToMinutes("06:00")).toBe(360);
    expect(timeToMinutes("24:00")).toBeNull();
    expect(minutesToTime(630)).toBe("10:30");
    expect(daysOf(WEEKDAYS)).toEqual([true, true, true, true, true, false, false]);
    expect(maskOf(daysOf(0b100_0101))).toBe(0b100_0101);
  });

  it("write runs of days, every day, and a window that wraps past midnight", () => {
    setLocale("en");
    expect(
      describeWindows(
        [BREAKFAST, { days: 0b111_1111, start_minute: 1_320, end_minute: 120 }, { days: 0b000_0101, start_minute: 600, end_minute: 660 }],
        windowWords(),
      ),
    ).toBe("Mon–Fri 06:00–10:30; Every day 22:00–02:00; Mon, Wed 10:00–11:00");
  });

  it("use the glossary's short weekday names in Vietnamese", async () => {
    await setLocale("vi");
    expect(describeWindows([BREAKFAST, { days: 0b110_0000, start_minute: 600, end_minute: 660 }], windowWords())).toBe(
      "T2–T6 06:00–10:30; T7, CN 10:00–11:00",
    );
  });
});

describe("an unavailable item's button", () => {
  it("says when an item with windows is sold", () => {
    const host = drawn(item([BREAKFAST]));
    expect(host.textContent).toContain("Unavailable");
    expect(host.querySelector('[data-outcome="item-sale-windows"]')?.textContent).toBe("Mon–Fri 06:00–10:30");
  });

  it("says only unavailable for an item sold at any time", () => {
    const host = drawn(item(undefined));
    expect(host.textContent).toBe("Unavailable");
    expect(host.querySelector('[data-outcome="item-sale-windows"]')).toBeNull();
  });
});
