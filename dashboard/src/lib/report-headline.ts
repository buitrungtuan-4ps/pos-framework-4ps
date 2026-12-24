// The four figures at the top of Reports (UX Phase 2): revenue, bills, the average bill and tax over
// the window, each beside the same figure for the period just before it.
//
// Pure, so the arithmetic is tested without a cloud. Dates are `YYYY-MM-DD` business dates, counted
// in whole days on the UTC calendar: a business date has no time of day, so no timezone moves it.

/** One day's takings, as much of `DailyRevenue` as the figures read. */
export type DayTakings = {
  readonly business_date: string;
  readonly bills: number;
  readonly net: number;
  readonly tax: number;
  readonly currency_code: string;
};

/** The window's four figures. `average` is `null` for a window with no bill. */
export type Headline = {
  readonly revenue: number;
  readonly bills: number;
  readonly average: number | null;
  readonly tax: number;
  readonly currency: string;
};

/** Sums the days into the four figures. The average is rounded half up to the minor unit. */
export function headline(days: readonly DayTakings[]): Headline {
  let revenue = 0;
  let bills = 0;
  let tax = 0;
  for (const day of days) {
    revenue += day.net;
    bills += day.bills;
    tax += day.tax;
  }
  return {
    revenue,
    bills,
    tax,
    average: bills === 0 ? null : Math.floor((revenue * 2 + bills) / (bills * 2)),
    currency: days.find((day) => day.currency_code)?.currency_code ?? "",
  };
}

const DAY_MS = 86_400_000;

function toDay(date: string): number | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) {
    return null;
  }
  const at = Date.parse(`${date}T00:00:00Z`);
  return Number.isNaN(at) ? null : Math.round(at / DAY_MS);
}

function fromDay(day: number): string {
  return new Date(day * DAY_MS).toISOString().slice(0, 10);
}

/**
 * The window the figures cover: the dates asked for, or, where one was left blank, the first or
 * last day the read returned. `null` when neither says.
 */
export function shownWindow(
  from: string,
  to: string,
  days: readonly DayTakings[],
): { from: string; to: string } | null {
  const dates = days.map((day) => day.business_date).sort();
  const start = from || dates[0];
  const end = to || dates[dates.length - 1];
  return start && end ? { from: start, to: end } : null;
}

/** The period of the same length that ends the day before `window` starts. */
export function previousWindow(window: { from: string; to: string }): { from: string; to: string } | null {
  const start = toDay(window.from);
  const end = toDay(window.to);
  if (start === null || end === null || end < start) {
    return null;
  }
  const length = end - start + 1;
  return { from: fromDay(start - length), to: fromDay(start - 1) };
}

/**
 * How `now` compares with `before`, as a whole percent with its sign ("+12%", "−5%", "0%"), or
 * `null` when there is nothing to compare against.
 */
export function change(now: number | null, before: number | null): string | null {
  if (now === null || before === null || before === 0) {
    return null;
  }
  const percent = Math.round(((now - before) * 100) / before);
  return percent > 0 ? `+${percent}%` : percent < 0 ? `−${Math.abs(percent)}%` : "0%";
}
