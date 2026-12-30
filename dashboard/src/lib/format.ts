// Small presentation helpers: locale-aware counts, relative ages, and money read as money rather
// than as the integer it travels as ([ADR-0134](../../../docs/adr/0134-a-currency-says-how-many-decimals-it-has.md),
// [ADR-0135](../../../docs/adr/0135-the-console-reads-money-the-way-the-till-does.md)). Nothing here
// reaches the network or holds state: the exponent a money figure needs arrives as an argument, and
// `state/money.ts` is the one place that binds it to a currency.

import { formatNumber, type NumberFormat } from "../../../packages/shared/format/money.js";
import { locale } from "../i18n";
import type { Money } from "../api/schemas";

/** A count, grouped for the active locale (e.g. `1,234`). */
export function formatCount(value: number): string {
  return new Intl.NumberFormat(locale()).format(value);
}

/**
 * A date formatter in the reader's language and always the Gregorian calendar (ADR-0370 decision 4).
 * A browser left to choose writes a Thai reader's year in the Buddhist one, beside a field that takes
 * the other.
 */
export const dateFormat = (options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat =>
  new Intl.DateTimeFormat(locale(), { calendar: "gregory", ...options });

/**
 * An absolute instant, as a date and a time the reader's locale writes (e.g. `23 Sep 2026, 14:05`).
 *
 * The one way the console prints a timestamp. It had three, and the third was the defect: three
 * places called `new Date(ms).toLocaleString()` with **no locale**, which renders in whatever the
 * browser is set to rather than the console the operator chose. That is not a cosmetic mismatch —
 * this console ships English and Vietnamese, which order the day and the month differently, so
 * `09/23` and `23/09` are the same instant written two ways and half the readings are wrong with
 * nothing on screen to say so.
 *
 * `dateStyle: "medium"` rather than the default, because it writes the month as a **name**. Passing
 * the locale fixes the three callers that forgot it; writing the month as a name means the reading
 * cannot be ambiguous even when the locale is one nobody here anticipated. `timeStyle: "short"`
 * drops the seconds, which no row in this console has ever needed.
 *
 * Renders in the **reader's** timezone, and says nothing about it — which is right for a
 * console-side record like "when did this key last sign in" and wrong for a store's own schedule.
 * `DateField` in the kit already draws that distinction for input, naming the store's zone beside
 * the field; the output side of it needs the store's published `locale.timezone` at the console,
 * which no API serves yet ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §26
 * is where that matters most). Until then, no caller here can claim a zone it does not have.
 *
 * A formatter per call, matching `formatCount` and `formatRelativeAge` beside it. Reusing one
 * across calls would mean keying a cache by locale for a saving nobody has measured, at a few rows
 * a render rather than a few hundred a keystroke.
 *
 * A value `Intl` refuses falls back to the raw number rather than throwing. That guard came from
 * the copy in `MySessions`, whose own note is the reason to keep it: a malformed row should not
 * blank the table it appears in. It costs nothing on the values that are fine.
 */
export function formatInstant(atMs: number): string {
  try {
    return dateFormat({ dateStyle: "medium", timeStyle: "short" }).format(atMs);
  } catch {
    return String(atMs);
  }
}

/**
 * An instant read in a named clock, with the clock named (e.g. `23 Sep 2026, 04:00 Asia/Tokyo`).
 *
 * [`formatInstant`] renders in the reader's timezone, which is right for a console-side record and
 * wrong for a store's own schedule. A wall-clock release is one instant per timezone
 * ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §2), so a report that
 * prints only the instant shows an operator in Ho Chi Minh City `02:00` against the Tokyo shop of a
 * "Monday 04:00 local" release. Correct as a moment, and not the review §26 rejected fire-time
 * conversion to obtain.
 *
 * The zone is printed, not merely applied. `04:00` with no clock beside it is the same ambiguity one
 * step along: the reader cannot tell whose four o'clock it is. `DateField` in the kit already prints
 * the IANA name beside a date input for this reason; this is the same promise on the way out.
 *
 * A `null` zone falls back to the reader's clock, which is what a release timed as a plain UTC
 * instant means — it has no per-store clock to name. A zone the browser's tzdb does not know does
 * the same: the cloud refuses an unknown IANA name at schedule time, so reaching this needs a
 * browser older than the cloud, and the reader's clock unlabelled is what every other timestamp in
 * the console shows anyway.
 */
export function formatInstantIn(atMs: number, zone: string | null): string {
  if (zone === null || zone === "") {
    return formatInstant(atMs);
  }
  try {
    const drawn = dateFormat({
      dateStyle: "medium",
      timeStyle: "short",
      timeZone: zone,
    }).format(atMs);
    return `${drawn} ${zone}`;
  } catch {
    return formatInstant(atMs);
  }
}

/**
 * A past instant as locale-aware relative text (e.g. `5 minutes ago`, `2 hours ago`). `seconds` is how
 * long ago the instant was (a non-negative age). Uses `Intl.RelativeTimeFormat`, so the phrasing is
 * localized by the platform without a catalogue entry per unit; the fleet view's "last seen" and the
 * health view's "last tick" both read through it.
 */
export function formatRelativeAge(seconds: number): string {
  const rtf = new Intl.RelativeTimeFormat(locale(), { numeric: "auto" });
  const age = Math.max(0, Math.round(seconds));
  if (age < 60) {
    return rtf.format(-age, "second");
  }
  if (age < 3600) {
    return rtf.format(-Math.round(age / 60), "minute");
  }
  if (age < 86_400) {
    return rtf.format(-Math.round(age / 3600), "hour");
  }
  return rtf.format(-Math.round(age / 86_400), "day");
}

/**
 * The marks the reader's locale writes numbers with: what groups the thousands, and what separates
 * the fraction. Read from `Intl` rather than listed here, so a locale added to the console gets the
 * right pair without anyone remembering a table.
 *
 * Both halves matter, and they are *swapped* between the two locales this console ships: English
 * writes `1,234.5`, Vietnamese writes `1.234,5`. A parser that assumed the English pair would read a
 * Vietnamese operator's `1.234` as one and a bit.
 *
 * This is the reader's locale, not the store's published `number_format`: a tenant's menu and a
 * report across stores belong to no one country, so the console draws with the reader's marks
 * (ADR-0136 amendment 1). What matters here is also that the two directions agree: whatever
 * `formatMinor` draws, `parseMoney` reads back.
 */
function separators(): { group: string; decimal: string } {
  const parts = new Intl.NumberFormat(locale()).formatToParts(1234.5);
  return {
    group: parts.find((part) => part.type === "group")?.value ?? ",",
    decimal: parts.find((part) => part.type === "decimal")?.value ?? ".",
  };
}

/**
 * The reader's marks as a number format the shared money formatter takes: groups of three, which is
 * how every language this console ships groups (ADR-0322 decision 4: where the console draws with
 * the reader's marks, it passes them to the same formatter). It names no symbol: the console writes
 * the currency's code beside the figure itself.
 */
function readerFormat(): NumberFormat {
  const { group, decimal } = separators();
  return { decimal_separator: decimal, group_separator: group, digits_per_group: 3 };
}

/**
 * An integer amount in a currency's smallest unit, read as money, with no currency code attached
 * (e.g. `150,000`, `1,049.00`). `exponent` is how many decimal places that currency has.
 *
 * Bare of the code because a form field shows the code as its own adornment and must not repeat it
 * inside the input; `formatMoney` is the one that appends it.
 *
 * Drawn by the one formatter the till and the guest page use, `packages/shared/format/money.js`
 * ([ADR-0322](../../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)),
 * with the reader's marks: the figure is read off the integer's digits, never divided, and padded to
 * the currency's width, so `1,049.5` — which is not a price anyone wrote — cannot appear where
 * `1,049.50` is meant.
 */
export function formatMinor(amountMinor: number, exponent: number | null): string {
  return formatNumber(amountMinor, exponent, readerFormat());
}

/**
 * An integer `Money` value read as money, with its currency code appended (e.g. `150,000 VND`,
 * `1,049.00 INR`).
 *
 * This used to format `amount_minor` directly and said why: *"the exponent is a locale-pack property
 * this presentation layer does not carry."* It carries one now (ADR-0135) — and what it printed in
 * the meantime was not an abstention but a wrong figure: a store on INR read ₹261.45 of net revenue
 * as `26,145 INR`, on the headline card the business is judged from.
 *
 * `exponent` is an argument rather than a lookup, so this stays a pure function of its inputs and
 * the state module stays the one place a fetched value lives — the same split the till made in
 * ADR-0134. Screens call `formatAmount` from `state/money.ts`, which binds the exponent for the
 * amount's own currency; nobody has to remember to pass the right number, and nobody can pass none.
 */
export function formatMoney(money: Money, exponent: number | null): string {
  return `${formatMinor(money.amount_minor, exponent)} ${money.currency_code}`;
}

/**
 * Whether `whole`, the part of a typed figure before its decimal mark, uses the grouping mark only
 * between groups of three digits after a first group of one to three: `1,049` and `1049` are, `25,50`
 * and `1,0000` are not.
 */
function wellGrouped(whole: string, group: string): boolean {
  const groups = whole.split(group);
  if (groups.length === 1) {
    return true;
  }
  const [first = "", ...others] = groups;
  return /^\d{1,3}$/.test(first) && others.every((part) => /^\d{3}$/.test(part));
}

/**
 * A figure an operator typed, in minor units, or `null` when it is not one the console can send.
 *
 * The inverse of `formatMinor`, and the direction that matters more: a wrong exponent when *reading*
 * merely looks wrong, while a wrong exponent when *writing* authors a different price.
 *
 * Whitespace is noise and is dropped, and so is the locale's grouping mark where it groups — an
 * operator who pastes back the `150,000` the field drew means 150000. A grouping mark is accepted
 * only between real groups of three digits in the whole part (`1,049`, `1.234.567`), never in the
 * fraction: in Vietnamese the mark is `.`, so `25.50` typed into a rupee box is not two thousand five
 * hundred and fifty rupees but a figure this cannot read, and is refused. What is left must be digits
 * and at most one decimal mark; anything else is refused rather than salvaged, because salvaging a
 * price is how `2,615` becomes a price nobody typed.
 *
 * More decimals than the currency has is refused for the same reason. Rounding `261.456` to `261.46`
 * would be a silent decision about somebody's menu.
 *
 * A currency whose decimals are not known (`exponent` null) reads no figure at all.
 */
export function parseMoney(text: string, exponent: number | null): number | null {
  if (exponent === null) {
    return null;
  }
  const { group, decimal } = separators();
  // `split`/`join` rather than a regex: the separators are literal characters handed over by `Intl`,
  // and compiling them into a pattern would need escaping in exchange for nothing.
  const compact = text.replace(/\s/g, "");
  // Where the whole part ends: at the locale's decimal mark, or at a `.` where `.` is not the group.
  const decimalAt = compact.includes(decimal) || group === "." ? compact.indexOf(decimal) : compact.indexOf(".");
  const whole = decimalAt < 0 ? compact : compact.slice(0, decimalAt);
  const rest = decimalAt < 0 ? "" : compact.slice(decimalAt);
  if (!wellGrouped(whole, group) || rest.includes(group)) {
    return null;
  }
  const bare = whole.split(group).join("") + rest;
  const [major = "", fraction = "", ...extra] = bare.split(decimal).join(".").split(".");
  if (extra.length > 0 || !/^\d*$/.test(major) || !/^\d*$/.test(fraction)) {
    return null;
  }
  if (major === "" && fraction === "") {
    return null;
  }
  if (fraction.length > exponent) {
    return null;
  }
  const scaled = `${major === "" ? "0" : major}${fraction.padEnd(exponent, "0")}`;
  const value = Number(scaled);
  return Number.isSafeInteger(value) ? value : null;
}

/**
 * A person's initials, for the account avatar (Wave 3 · Stage 6).
 *
 * The first character of the first and last word, so "Nguyễn Thị Hương" reads NH rather than NT. A
 * single word gives one letter — two letters from one word would be inventing an initial the person
 * does not have, and a Vietnamese given name is often the one word here.
 *
 * `Array.from` rather than indexing, because a name may begin with a character outside the basic
 * plane, where `name[0]` is half a surrogate pair and renders as a replacement glyph. `toLocaleUpperCase`
 * rather than `toUpperCase`, because case is locale-dependent (Turkish dotless ı is the standard
 * example) and this is the operator's own name.
 *
 * A name with no letters at all — empty, or whitespace — gives an empty string. The caller decides
 * what to draw instead; an avatar is not the place to guess.
 */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter((word) => word.length > 0);
  const first = words[0];
  if (first === undefined) {
    return "";
  }
  const last = words[words.length - 1] as string;
  const letters = words.length === 1 ? [first] : [first, last];
  return letters
    .map((word) => Array.from(word)[0] ?? "")
    .join("")
    .toLocaleUpperCase(locale());
}
