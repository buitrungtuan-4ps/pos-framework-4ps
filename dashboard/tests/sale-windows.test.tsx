// A placement's sale windows (ADR-0292 decision 3): weekly dayparts an item is sold in, edited as
// a checkbox per weekday and two HH:MM times, sent as a Monday = bit 0 mask and minutes of day.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { MenuPlacement } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import {
  describeSaleWindows,
  forSaleLabel,
  MOST_SALE_WINDOWS,
  newSaleWindow,
  saleWindowDrafts,
  saleWindowsFrom,
} from "../src/lib/sale-windows";
import { PlacementEditor } from "../src/screens/catalog/PlacementEditor";
import { weekdayNames } from "../src/lib/weekdays";
import { minutesToTime, timeToMinutes } from "../../packages/shared/time/weekly-windows";

const createPlacement = vi.fn();
const toastError = vi.fn();
const updatePlacement = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    createPlacement: (...args: unknown[]) => createPlacement(...args),
    updatePlacement: (...args: unknown[]) => updatePlacement(...args),
  },
  ApiError: class ApiError extends Error {},
}));

vi.mock("../src/components/Toast", () => ({
  toast: { ok: vi.fn(), error: (message: string) => toastError(message) },
}));

const WEEKDAYS = 0b001_1111;
const ITEM_ID = "01M2219ITEM000000000000000";

beforeEach(() => setLocale("en"));
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("sale windows as the editor holds them", () => {
  it("turns HH:MM into minutes of day and back", () => {
    expect(timeToMinutes("06:00")).toBe(360);
    expect(timeToMinutes("23:59")).toBe(1_439);
    expect(timeToMinutes("24:00")).toBeNull();
    expect(timeToMinutes("6.30")).toBeNull();
    expect(minutesToTime(630)).toBe("10:30");
  });

  it("round-trips a stored window, a wrapping one included", () => {
    const stored = [
      { days: WEEKDAYS, start_minute: 360, end_minute: 630 },
      { days: 0b110_0000, start_minute: 1_320, end_minute: 120 },
    ];
    expect(saleWindowsFrom(saleWindowDrafts(stored))).toEqual({ windows: stored });
  });

  it("sends no windows as an empty list, which sells whenever the menu is", () => {
    expect(saleWindowsFrom([])).toEqual({ windows: [] });
    expect(saleWindowDrafts(undefined)).toEqual([]);
  });

  it("names the window POS Cloud would refuse, by its number", () => {
    const fine = newSaleWindow();
    expect(saleWindowsFrom([fine, { ...fine, days: fine.days.map(() => false) }])).toEqual({
      error: "Time window 2: choose at least one day.",
    });
    expect(saleWindowsFrom([{ ...fine, end: "" }])).toEqual({
      error: "Time window 1: enter a start and an end time.",
    });
    expect(saleWindowsFrom([{ ...fine, start: "09:00", end: "09:00" }])).toEqual({
      error: "Time window 1: the start and end cannot be the same time.",
    });
  });

  it("describes runs of days and every day in one line", () => {
    expect(
      describeSaleWindows([
        { days: WEEKDAYS, start_minute: 360, end_minute: 630 },
        { days: 0b111_1111, start_minute: 1_080, end_minute: 1_320 },
        { days: 0b000_0101, start_minute: 600, end_minute: 660 },
      ]),
    ).toBe("Mon–Fri 06:00–10:30; Every day 18:00–22:00; Mon, Wed 10:00–11:00");
  });

  it("names the days from the catalogue, the glossary's T2…CN in Vietnamese, as Campaigns does", () => {
    setLocale("vi");
    expect(weekdayNames()).toEqual(["T2", "T3", "T4", "T5", "T6", "T7", "CN"]);
    expect(describeSaleWindows([{ days: WEEKDAYS, start_minute: 360, end_minute: 630 }])).toBe("T2–T6 06:00–10:30");
    setLocale("en");
  });

  it("says in the placements table whether an item is for sale, and when", () => {
    expect(forSaleLabel(true, undefined)).toBe("Yes");
    expect(forSaleLabel(true, [{ days: WEEKDAYS, start_minute: 360, end_minute: 630 }])).toBe(
      "Yes, Mon–Fri 06:00–10:30",
    );
    expect(forSaleLabel(false, [{ days: WEEKDAYS, start_minute: 360, end_minute: 630 }])).toBe("No");
  });
});

describe("the placement editor's sale windows", () => {
  const placement = (availability: MenuPlacement["availability"]): MenuPlacement =>
    ({
      tenant_id: "01M2219TENANT0000000000000",
      menu_id: "01M2219MENU000000000000000",
      menu_item_id: ITEM_ID,
      menu_section_id: null,
      available: true,
      prices: [],
      availability,
      etag: "W/\"3\"",
    }) as unknown as MenuPlacement;

  const mount = (opened: MenuPlacement | null) => {
    const onSaved = vi.fn(async () => undefined);
    render(() => (
      <PlacementEditor
        target={{ placement: opened }}
        tenantId="01M2219TENANT0000000000000"
        menuId="01M2219MENU000000000000000"
        items={[{ menu_item_id: ITEM_ID, name: "Breakfast pizza (demo)", name_translations: {} }]}
        sections={[]}
        currencies={["VND"]}
        busy={false}
        setBusy={() => undefined}
        onClose={() => undefined}
        onSaved={onSaved}
      />
    ));
    return onSaved;
  };

  it("saves an added window as a weekday mask and minutes", async () => {
    updatePlacement.mockResolvedValue(undefined);
    mount(placement([]));
    fireEvent.click(screen.getByRole("button", { name: "Add a time window" }));
    const window = screen.getByRole("group", { name: "Time window 1" });
    for (const day of ["Sat", "Sun"]) {
      fireEvent.click(window.querySelectorAll("input[type=checkbox]")[day === "Sat" ? 5 : 6] as Element);
    }
    const [from, until] = [...window.querySelectorAll("input[type=time]")] as HTMLInputElement[];
    fireEvent.input(from as HTMLInputElement, { target: { value: "06:00" } });
    // The row is edited in place, not rebuilt, so the time field keeps the operator's cursor.
    expect(screen.getByRole("group", { name: "Time window 1" })).toBe(window);
    fireEvent.input(until as HTMLInputElement, { target: { value: "10:30" } });
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    await waitFor(() => expect(updatePlacement).toHaveBeenCalledTimes(1));
    expect(updatePlacement.mock.calls[0]?.[7]).toEqual([{ days: WEEKDAYS, start_minute: 360, end_minute: 630 }]);
  });

  it("clears every window with an empty list rather than leaving the stored ones", async () => {
    updatePlacement.mockResolvedValue(undefined);
    mount(placement([{ days: WEEKDAYS, start_minute: 360, end_minute: 630 }]));
    fireEvent.click(screen.getByRole("button", { name: "Remove this window" }));
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    await waitFor(() => expect(updatePlacement).toHaveBeenCalledTimes(1));
    expect(updatePlacement.mock.calls[0]?.[7]).toEqual([]);
  });

  it("refuses a window with no day before anything is sent", () => {
    mount(placement([{ days: 0b000_0001, start_minute: 360, end_minute: 630 }]));
    const window = screen.getByRole("group", { name: "Time window 1" });
    fireEvent.click(window.querySelector("input[type=checkbox]") as Element);
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    expect(toastError).toHaveBeenCalledWith("Time window 1: choose at least one day.");
    expect(updatePlacement).not.toHaveBeenCalled();
  });

  it(`offers no more than ${MOST_SALE_WINDOWS} windows`, () => {
    mount(placement(Array.from({ length: MOST_SALE_WINDOWS }, () => ({ days: 1, start_minute: 0, end_minute: 60 }))));
    expect(screen.getByRole("button", { name: "Add a time window" })).toHaveProperty("disabled", true);
    screen.getByText(`An item takes at most ${MOST_SALE_WINDOWS} windows.`);
  });
});
