// Calendar dates as the console's date field types and shows them (UX Phase 2).
//
// A value is always an ISO business date, `YYYY-MM-DD`, which is what every route takes. What the
// operator reads and types follows the console's language: `dd/mm/yyyy` in Vietnamese, the ISO form
// in English. A native `<input type="date">` cannot do this: it takes its format from the browser's
// locale, not the page's, so a Vietnamese console on an English browser showed mm/dd/yyyy.
//
// Pure and on the UTC calendar: a business date has no time of day, so no timezone moves it.

/** How a date is typed and shown. */
export type DatePattern = "dd/mm/yyyy" | "yyyy-mm-dd";

const ISO = /^(\d{4})-(\d{2})-(\d{2})$/;

/** The year, month (1–12) and day of an ISO date, or `null` for anything that is not a real date. */
export function partsOf(iso: string): { year: number; month: number; day: number } | null {
  const match = ISO.exec(iso);
  if (!match) {
    return null;
  }
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const at = new Date(Date.UTC(year, month - 1, day));
  return at.getUTCFullYear() === year && at.getUTCMonth() === month - 1 && at.getUTCDate() === day
    ? { year, month, day }
    : null;
}

/** The ISO date of `year`, `month` (1–12, may overflow) and `day` (may overflow). */
export function isoOf(year: number, month: number, day: number): string {
  return new Date(Date.UTC(year, month - 1, day)).toISOString().slice(0, 10);
}

/** An ISO date as the pattern shows it; anything else as it was given. */
export function formatDate(iso: string, pattern: DatePattern): string {
  const parts = partsOf(iso);
  if (parts === null || pattern === "yyyy-mm-dd") {
    return iso;
  }
  const two = (value: number) => String(value).padStart(2, "0");
  return `${two(parts.day)}/${two(parts.month)}/${parts.year}`;
}

/**
 * What the operator typed, as an ISO date, or `null` when it is not a real date in the pattern.
 * Day and month may be one digit ("5/3/2026"), and `.` or `-` may stand for `/` in `dd/mm/yyyy`.
 */
export function parseDate(typed: string, pattern: DatePattern): string | null {
  const text = typed.trim();
  if (pattern === "yyyy-mm-dd") {
    return partsOf(text) === null ? null : text;
  }
  const match = /^(\d{1,2})[/.-](\d{1,2})[/.-](\d{4})$/.exec(text);
  if (!match) {
    return null;
  }
  const iso = isoOf(Number(match[3]), Number(match[2]), Number(match[1]));
  const parts = partsOf(iso);
  return parts !== null && parts.day === Number(match[1]) && parts.month === Number(match[2]) ? iso : null;
}

/** Whether `iso` is within `[min, max]`, either end optional. ISO dates compare as strings. */
export function within(iso: string, min?: string, max?: string): boolean {
  return (!min || iso >= min) && (!max || iso <= max);
}

/**
 * The weeks of `month` in `year`, Monday first, as ISO dates, with `null` before the first day and
 * after the last so every week has seven cells.
 */
export function monthWeeks(year: number, month: number): (string | null)[][] {
  const first = new Date(Date.UTC(year, month - 1, 1));
  const lead = (first.getUTCDay() + 6) % 7;
  const days = new Date(Date.UTC(year, month, 0)).getUTCDate();
  const cells: (string | null)[] = [
    ...Array.from({ length: lead }, () => null),
    ...Array.from({ length: days }, (_, index) => isoOf(year, month, index + 1)),
  ];
  while (cells.length % 7 !== 0) {
    cells.push(null);
  }
  const weeks: (string | null)[][] = [];
  for (let at = 0; at < cells.length; at += 7) {
    weeks.push(cells.slice(at, at + 7));
  }
  return weeks;
}
