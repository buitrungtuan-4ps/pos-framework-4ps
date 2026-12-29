// Money is integer minor units the whole way (ADR-0028): đồng for VND, never a float. The wire shape
// mirrors `pos_proto::Money`. Drawing it is the shared formatter's job (ADR-0322), which reads the
// figure off the integer's digits, so no rounding error can slip in on the way to the screen.

import type { NumberFormat } from "../../../packages/shared/format/money.js";

export interface Money {
  currency_code: string;
  amount_minor: number;
}

export interface Ratio {
  numerator: number;
  denominator: number;
}

export interface Quantity {
  milli: number;
}

// How many decimal places a currency has, for the window before the store's own answer syncs
// ([ADR-0134](../../../docs/adr/0134-a-currency-says-how-many-decimals-it-has.md)).
//
// This was the authority, and that was the bug. It read `MINOR_DIGITS[code] ?? 0`, and the `?? 0`
// was right for the đồng and the yen — the two currencies this app started with — and silently
// wrong for the rupee, whose pack has shipped since ADR-0105. ₹261.45 drew as `INR 26,145`, and
// `parseWhole` put a cashier's typed discount out by a hundred in the other direction.
//
// The store's exponent now arrives on `GET /api/locale` beside its currency, and this is only the
// never-blank fallback, the same contract `fallbackQuickCash` and `DEFAULT_FLOOR` keep. It is
// consulted for exactly one currency in practice: before the locale read lands, `storeCurrency()`
// is `DEFAULT_CURRENCY`, and a store that *has* synced published the exponent in the same node as
// the currency — so the two are never out of step after boot.
//
// A currency in neither the published node nor this table has no answer here, `null`: any number would
// be a guess, and one out by a hundred on a typed amount. Its figures are drawn `—` and a typed one is
// refused until the store's own answer lands, which the node that names the currency always carries.
const FALLBACK_EXPONENT: Record<string, number> = { VND: 0, JPY: 0, INR: 2, USD: 2 };

// The compiled-in exponent for a currency, for the window before the store's own has synced.
export function fallbackExponent(currencyCode: string): number | null {
  return FALLBACK_EXPONENT[currencyCode] ?? null;
}

export function money(currencyCode: string, amountMinor: number): Money {
  return { currency_code: currencyCode, amount_minor: amountMinor };
}

export function addMoney(a: Money, b: Money): Money {
  return { currency_code: a.currency_code, amount_minor: a.amount_minor + b.amount_minor };
}

// A percentage of an amount, in **whole** minor units.
//
// Not a style preference. `Money.amount_minor` is an `i64` on the wire, and the edge's deserializer
// refuses a fraction outright — a till that sent one got back a type error and showed the cashier a
// generic store error with the guest standing there. JavaScript has a single number type, so
// "integer" here means the value that *leaves* this function is one: the division is rounded rather
// than left to produce 15236.65.
//
// Half away from zero, which is what `Money::round_to_increment` does on the edge, so a figure this
// screen suggests and a figure the edge would have computed agree rather than differing by a unit.
export function percentOf(amountMinor: number, percent: number): number {
  const negative = amountMinor < 0;
  const scaled = Math.abs(amountMinor) * percent;
  const rounded = Math.trunc((scaled * 2 + 100) / 200);
  return negative ? -rounded : rounded;
}

// Snaps an amount to the nearest multiple of `increment`, halves away from zero.
//
// The mirror of `Money::round_to_increment` on the edge. A fact about a country's **coinage**, not
// about its tax: Vietnam's smallest note is 1,000 đồng and India's smallest coin is the rupee, so an
// amount off the increment is one nobody can hand over. An `increment` of zero or less means the
// country rounds nothing — Japan, where the 1-yen coin circulates — and the amount passes through.
//
// The halving is written as a doubled comparison rather than `increment / 2`, so an odd increment
// cannot round its own midpoint on a half unit that then multiplies back up.
export function roundToIncrement(amountMinor: number, increment: number): number {
  if (increment <= 0) {
    return amountMinor;
  }
  const negative = amountMinor < 0;
  const steps = Math.trunc((Math.abs(amountMinor) * 2 + increment) / (increment * 2));
  const rounded = steps * increment;
  return negative ? -rounded : rounded;
}

export function quantity(whole: number): Quantity {
  return { milli: whole * 1000 };
}

// How a store writes money: its marks, its currency's decimals (ADR-0134) and, where its country pack
// names one, the symbol and where it goes (ADR-0136, ADR-0322). The types and the formatter are the
// one copy in `packages/shared/format/money.js`, which the console and the guest page draw with
// too, so a figure reads the same on all three and on the receipt (its vectors hold all four to it).
//
// `MoneyStyle` is one value rather than two arguments, mirroring `MoneyStyle` in
// `crates/pos-edge-printing`, so no caller can pair one store's exponent with another store's marks.
export type { MoneyStyle, NumberFormat } from "../../../packages/shared/format/money.js";

// The marks this app uses until a store's own have synced — the common `1,234.50`, and deliberately
// not Vietnam's, for the reason `FALLBACK_EXPONENT` is a table of named currencies rather than a
// guess: the till boots before it knows what country it is in, and the widespread convention is the
// one least likely to be wrong on a screen nobody has configured yet. It names no symbol, so money
// reads with the ISO code before it (`VND 49,000`), the never-blank fallback of ADR-0322 decision 3.
//
// `pos-proto`'s own `NumberFormat::default` is the same triple, and its test says so by name.
export const FALLBACK_NUMBER_FORMAT: NumberFormat = {
  decimal_separator: ".",
  group_separator: ",",
  digits_per_group: 3,
};

// A display string for an amount, read off the integer's digits with no division and no float:
// `49.000₫` where the store publishes Vietnam's marks and symbol, `JPY 1,000` where its pack names
// no symbol. The symbol comes only from the published format, never from the currency code — the
// `if (VND)` branch this file carried is gone (ADR-0322 decision 2).
//
// The style is supplied rather than looked up, so this stays a pure function of its arguments and
// the store stays the one place a published value lives. Screens use `formatAmount` from the store,
// which binds it; nobody has to remember to pass the right style, and nobody *can* pass none.
export { formatMoney } from "../../../packages/shared/format/money.js";

// How many, for a ticket row. Thousandths on the wire so a half or a weighed item can be expressed
// (`pos_proto::Quantity`), and integer ops only on the way out, for the reason money uses them: a
// float here would eventually render 2.9999999 beside a price.
//
// A whole number prints bare — "3", not "3.000" — because that is what almost every line is and the
// zeros are noise on a screen read at arm's length. A fraction prints only the digits it has.
export function formatQuantity(milli: number): string {
  const negative = milli < 0;
  const abs = Math.abs(milli);
  const whole = Math.trunc(abs / 1000);
  const fraction = abs % 1000;
  const sign = negative ? "-" : "";
  if (fraction === 0) {
    return `${sign}${whole}`;
  }
  return `${sign}${whole}.${fraction.toString().padStart(3, "0").replace(/0+$/, "")}`;
}

// The banknotes a cashier is most often handed, in minor units, per currency — the pay pad's
// quick-cash keys **until the store's locale syncs**.
//
// This table used to be the authority, and that was the bug ADR-0105 closes: which notes a guest
// carries is a fact about a country's cash, not about this app, so it now arrives on the `locale`
// config node with everything else the cloud publishes. A store trading in a currency nobody had
// typed in here got a till with one button, and the fix was a front-end edit and a release.
//
// It survives as the **fallback** for the window before `applyLocale` applies, which is the same
// never-blank contract as `DEFAULT_FLOOR` and `DEFAULT_CURRENCY`. A currency with no row still gets
// no keys, only the exact amount: the exact amount is always tenderable, and guessing denominations
// would put wrong buttons on a real till.
const QUICK_CASH: Record<string, readonly number[]> = {
  VND: [50_000, 100_000, 200_000],
  JPY: [1_000, 5_000, 10_000],
  INR: [10_000, 20_000, 50_000],
  USD: [2_000, 5_000, 10_000],
};

// The compiled-in keys for a currency, for the window before the store's own list has synced.
export function fallbackQuickCash(currencyCode: string): readonly number[] {
  return QUICK_CASH[currencyCode] ?? [];
}

// How many quick-cash keys the pad draws beside the exact amount. Four, so the exact key, the piles
// and "other amount" fill three rows of the pad's two columns, which a phone shows without scrolling.
const QUICK_CASH_KEYS = 4;

// The quick-cash keys to draw: for each of the store's notes, the smallest pile of that note that
// covers `atLeast`, ascending. A 305,250₫ bill offers 350,000₫ and 400,000₫, what a guest holding
// 50,000₫ or 100,000₫ notes hands over, and not only the one note large enough on its own.
//
// It used to be "every note at least as large as the bill". That is the same answer while the bill
// is smaller than the largest note, and no answer at all above it: Vietnam's largest note is
// 500,000₫, so a family's 1,234,000₫ dinner offered the exact amount and nothing else, and a cashier
// handed 1,300,000₫ could neither record it nor see the change.
//
// Only the piles of the largest notes are kept. A pile of small notes lands within a coin of the
// exact amount, which the exact key already offers, and a pile equal to `atLeast` is that key again.
// Integer arithmetic throughout (ADR-0028): the pile is counted with a remainder, not a division
// rounded up.
export function quickCashFor(
  denominations: readonly number[],
  atLeast: number,
): readonly number[] {
  const piles = new Set<number>();
  const largestFirst = denominations.filter((note) => note > 0).sort((a, b) => b - a);
  for (const note of largestFirst) {
    if (piles.size === QUICK_CASH_KEYS) {
      break;
    }
    const whole = (atLeast - (atLeast % note)) / note;
    const count = Math.max(1, atLeast % note === 0 ? whole : whole + 1);
    const pile = count * note;
    if (pile > atLeast) {
      piles.add(pile);
    }
  }
  return [...piles].sort((a, b) => a - b);
}

// Parse a whole-đồng figure a cashier typed into minor units. Digits only; anything else is `null`
// so the caller can refuse it rather than settle a wrong amount; so is any figure in a currency whose
// decimals are not known (`exponent` null), and so is a figure whose last separator does not set off three
// digits: "100.50" is a decimal, and dropping its point would make it 10,050.
export function parseWhole(text: string, exponent: number | null): number | null {
  if (/[.,_](?!\d{3}$)[^.,_]*$/.test(text.trim())) {
    return null;
  }
  const cleaned = text.replace(/[\s,._]/g, "");
  if (exponent === null || cleaned === "" || !/^\d+$/.test(cleaned)) {
    return null;
  }
  return Number(cleaned) * 10 ** exponent;
}

// A percentage a cashier typed, as an exact rate in basis points (ADR-0314): "10" is 1000/10000,
// "12.5" or "12,5" is 1250/10000. Above 0% and at most 100%, with at most two decimals; anything
// else is `null`. Integer digits the whole way, never a float, and the till never applies it: the
// edge turns it into an amount by the store's rounding.
export function parsePercent(text: string): Ratio | null {
  const match = /^(\d{1,3})(?:[.,](\d{1,2}))?$/.exec(text.trim());
  if (match === null) {
    return null;
  }
  const whole = Number(match[1]);
  const fraction = Number((match[2] ?? "").padEnd(2, "0"));
  const basisPoints = whole * 100 + fraction;
  return basisPoints > 0 && basisPoints <= 10_000 ? { numerator: basisPoints, denominator: 10_000 } : null;
}
