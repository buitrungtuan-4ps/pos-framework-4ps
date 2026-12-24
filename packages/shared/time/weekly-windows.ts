// Weekly windows (`PublishedSchedule`) as both front ends show them: a 7-bit weekday mask, Monday =
// bit 0, and a half-open span of minutes of the day that wraps past midnight when the end comes
// first. A campaign's schedule and a placement's sale windows (ADR-0292 decision 3) are this shape.
//
// Pure functions with no imports: the words (weekday names, "every day", the window's layout) come
// from the caller's own catalogue, so the till and the console say them in their own language.

/** One weekly window as the wire carries it. */
export interface WeeklyWindow {
  readonly days: number;
  readonly start_minute: number;
  readonly end_minute: number;
}

/** The seven weekdays, Monday first: index i is bit i of the mask. */
export const WEEKDAY_BITS = [0, 1, 2, 3, 4, 5, 6] as const;

const ALL_DAYS = 0b0111_1111;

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

/** A mask as one flag per weekday, Monday first. */
export function daysOf(mask: number): boolean[] {
  return WEEKDAY_BITS.map((bit) => ((mask >> bit) & 1) === 1);
}

/** One flag per weekday, Monday first, as a mask. */
export function maskOf(days: readonly boolean[]): number {
  return days.reduce((mask, on, bit) => (on ? mask | (1 << bit) : mask), 0);
}

/** The words a window is written in, from the caller's catalogue. */
export interface WindowWords {
  /** Monday to Sunday, short. */
  readonly weekdays: readonly string[];
  readonly everyDay: string;
  /** One window, from its days and its two times. */
  readonly window: (days: string, start: string, end: string) => string;
}

/** A mask as runs of days: `Mon–Fri`, `Mon, Wed`, or every day. */
export function describeDays(mask: number, words: WindowWords): string {
  if ((mask & ALL_DAYS) === ALL_DAYS) {
    return words.everyDay;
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
    const names = words.weekdays.slice(bit, last + 1);
    runs.push(last - bit >= 2 ? `${names[0]}–${names[names.length - 1]}` : names.join(", "));
    bit = last + 1;
  }
  return runs.join(", ");
}

/** Every window in one line, `Mon–Fri 06:00–10:30; Every day 18:00–22:00`. */
export function describeWindows(windows: readonly WeeklyWindow[], words: WindowWords): string {
  return windows
    .map((window) =>
      words.window(describeDays(window.days, words), minutesToTime(window.start_minute), minutesToTime(window.end_minute)),
    )
    .join("; ");
}
