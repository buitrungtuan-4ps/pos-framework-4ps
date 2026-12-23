// The console's words for a week: Monday to Sunday, short, from its own catalogue (`weekday.*`,
// "T2…CN" in Vietnamese per the glossary), and a weekly window in those words. One source for a
// campaign's schedule and a placement's sale windows, so the two screens name a day alike; the
// arithmetic is the shared `packages/shared/time/weekly-windows.ts` the till uses too.

import { t, type MessageKey } from "../i18n";
import type { WindowWords } from "../../../packages/shared/time/weekly-windows";

/** Monday first: index i is bit i of a weekday mask. */
export const WEEKDAY_KEYS: readonly MessageKey[] = [
  "weekday.mon",
  "weekday.tue",
  "weekday.wed",
  "weekday.thu",
  "weekday.fri",
  "weekday.sat",
  "weekday.sun",
];

/** Monday to Sunday, short, in the console's language. */
export function weekdayNames(): string[] {
  return WEEKDAY_KEYS.map((key) => t(key));
}

/** The console's words for a weekly window, in the language it is showing. */
export function windowWords(): WindowWords {
  return {
    weekdays: weekdayNames(),
    everyDay: t("saleWindows.everyDay"),
    window: (days, start, end) => t("saleWindows.window", { days, start, end }),
  };
}
