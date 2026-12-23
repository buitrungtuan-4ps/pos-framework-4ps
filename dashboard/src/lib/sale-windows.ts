// A placement's sale windows (ADR-0292 decision 3): the weekly dayparts an item is sold in.
//
// The wire shape is `PublishedSchedule` — a 7-bit weekday mask (Monday = bit 0) and a half-open
// minute-of-day range, which wraps past midnight when the end is before the start. The editor
// works in `HH:MM` text and one checkbox per weekday, so this module turns one into the other and
// says, before the request goes, which window POS Cloud would refuse and why. The server keeps the
// same three rules (`availability_violations`) and stays the authority; this only saves a round
// trip and names the window by its position.

import { locale, t, type MessageKey } from "../i18n";
import type { components } from "../api/generated/admin";

export type SaleWindow = components["schemas"]["PublishedSchedule"];

/** The most windows one placement carries — POS Cloud's `MOST_AVAILABILITY_WINDOWS`. */
export const MOST_SALE_WINDOWS = 14;

const ALL_DAYS = 0b0111_1111;

/** One window as the editor holds it: a checkbox per weekday, Monday first, and two `HH:MM` texts. */
export interface SaleWindowDraft {
  readonly days: readonly boolean[];
  readonly start: string;
  readonly end: string;
}

/** Minutes of day as `HH:MM` (`630` → `"10:30"`). */
export function minutesToTime(total: number): string {
  const hours = Math.floor(total / 60);
  const minutes = total % 60;
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

/** An `HH:MM` text as minutes of day, or `null` when malformed or out of range. */
export function timeToMinutes(text: string): number | null {
  const match = /^(\d{1,2}):(\d{2})$/.exec(text.trim());
  if (!match) {
    return null;
  }
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  return hours > 23 || minutes > 59 ? null : hours * 60 + minutes;
}

/** A new window: every day, the lunch hours, for the operator to narrow. */
export function newSaleWindow(): SaleWindowDraft {
  return { days: Array.from({ length: 7 }, () => true), start: "11:00", end: "14:00" };
}

/** The stored windows as drafts, in their order. */
export function saleWindowDrafts(windows: readonly SaleWindow[] | undefined): SaleWindowDraft[] {
  return (windows ?? []).map((window) => ({
    days: Array.from({ length: 7 }, (_, bit) => ((window.days >> bit) & 1) === 1),
    start: minutesToTime(window.start_minute),
    end: minutesToTime(window.end_minute),
  }));
}

/**
 * The drafts as the windows to send, or the first refusal, worded with the window's number.
 * No drafts is `[]`: the item is sold whenever the menu is.
 */
export function saleWindowsFrom(
  drafts: readonly SaleWindowDraft[],
): { readonly windows: SaleWindow[] } | { readonly error: string } {
  const windows: SaleWindow[] = [];
  for (const [index, draft] of drafts.entries()) {
    const refusal = (key: MessageKey) => ({ error: t(key, { number: index + 1 }) });
    const days = draft.days.reduce((mask, on, bit) => (on ? mask | (1 << bit) : mask), 0);
    if (days === 0) {
      return refusal("saleWindows.daysRequired");
    }
    const start = timeToMinutes(draft.start);
    const end = timeToMinutes(draft.end);
    if (start === null || end === null) {
      return refusal("saleWindows.timeInvalid");
    }
    if (start === end) {
      return refusal("saleWindows.sameMinute");
    }
    windows.push({ days, start_minute: start, end_minute: end });
  }
  return { windows };
}

/** Monday to Sunday, short, in the console's language. */
export function weekdayNames(): string[] {
  const format = new Intl.DateTimeFormat(locale(), { weekday: "short", timeZone: "UTC" });
  // 2024-01-01 was a Monday.
  return Array.from({ length: 7 }, (_, index) => format.format(new Date(Date.UTC(2024, 0, 1 + index))));
}

/** A weekday mask as runs of days: `Mon–Fri`, `Mon, Wed`, or every day. */
function describeDays(mask: number, names: readonly string[]): string {
  if ((mask & ALL_DAYS) === ALL_DAYS) {
    return t("saleWindows.everyDay");
  }
  const runs: string[] = [];
  let bit = 0;
  while (bit < 7) {
    if (((mask >> bit) & 1) === 0) {
      bit += 1;
      continue;
    }
    let last = bit;
    while (last + 1 < 7 && ((mask >> (last + 1)) & 1) === 1) {
      last += 1;
    }
    runs.push(last - bit >= 2 ? `${names[bit]}–${names[last]}` : names.slice(bit, last + 1).join(", "));
    bit = last + 1;
  }
  return runs.join(", ");
}

/** Every window in one line, `Mon–Fri 06:00–10:30; Every day 18:00–22:00`. */
export function describeSaleWindows(windows: readonly SaleWindow[]): string {
  const names = weekdayNames();
  return windows
    .map((window) =>
      t("saleWindows.window", {
        days: describeDays(window.days, names),
        start: minutesToTime(window.start_minute),
        end: minutesToTime(window.end_minute),
      }),
    )
    .join("; ");
}

/** Whether an item is for sale on a menu, and when: `Yes`, `Yes, Mon–Fri 06:00–10:30`, or `No`. */
export function forSaleLabel(available: boolean, windows: readonly SaleWindow[] | undefined): string {
  if (!available) {
    return t("catalog.availableNo");
  }
  return windows && windows.length > 0
    ? t("catalog.availableAt", { windows: describeSaleWindows(windows) })
    : t("catalog.availableYes");
}
