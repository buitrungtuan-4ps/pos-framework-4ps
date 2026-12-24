// A placement's sale windows (ADR-0292 decision 3): the weekly dayparts an item is sold in.
//
// The wire shape is `PublishedSchedule` — a 7-bit weekday mask (Monday = bit 0) and a half-open
// minute-of-day range, which wraps past midnight when the end is before the start. The editor
// works in `HH:MM` text and one checkbox per weekday, so this module turns one into the other and
// says, before the request goes, which window POS Cloud would refuse and why. The server keeps the
// same three rules (`availability_violations`) and stays the authority; this only saves a round
// trip and names the window by its position.

import { t, type MessageKey } from "../i18n";
import type { components } from "../api/generated/admin";
import {
  daysOf,
  describeWindows,
  maskOf,
  minutesToTime,
  timeToMinutes,
} from "../../../packages/shared/time/weekly-windows";
import { windowWords } from "./weekdays";

export type SaleWindow = components["schemas"]["PublishedSchedule"];

/** The most windows one placement carries — POS Cloud's `MOST_AVAILABILITY_WINDOWS`. */
export const MOST_SALE_WINDOWS = 14;

/** One window as the editor holds it: a checkbox per weekday, Monday first, and two `HH:MM` texts. */
export interface SaleWindowDraft {
  readonly days: readonly boolean[];
  readonly start: string;
  readonly end: string;
}

/** A new window: every day, the lunch hours, for the operator to narrow. */
export function newSaleWindow(): SaleWindowDraft {
  return { days: Array.from({ length: 7 }, () => true), start: "11:00", end: "14:00" };
}

/** The stored windows as drafts, in their order. */
export function saleWindowDrafts(windows: readonly SaleWindow[] | undefined): SaleWindowDraft[] {
  return (windows ?? []).map((window) => ({
    days: daysOf(window.days),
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
    const days = maskOf(draft.days);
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

/** Every window in one line, `Mon–Fri 06:00–10:30; Every day 18:00–22:00`. */
export function describeSaleWindows(windows: readonly SaleWindow[]): string {
  return describeWindows(windows, windowWords());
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
