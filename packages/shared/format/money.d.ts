// Money as a person reads it, drawn once for the till, the console and the guest page
// ([ADR-0322](../../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)).
//
// A plain ES module with JSDoc types, so the guest page can load it with no build step and the two
// TypeScript front ends import it through this file, which holds its types and this account: a guest
// downloads `money.js`, so what it does not run is kept here.
//
// **Integer only.** `amount_minor` is an integer in the currency's minor unit (ADR-0028), and the
// figure is read off its decimal digits: the last `exponent` digits are the fraction and the rest are
// grouped. Nothing is divided, no float is formed, and no `Intl` currency style is asked, so the
// string cannot disagree with the integer it came from — or with the receipt, whose `format_money`
// in `crates/pos-edge-printing` draws the same digits, marks and groups (`money-vectors.json` holds
// both to it).
//
// **The symbol comes from the published format, never from the currency code.** A format that names
// a symbol and a known position draws it there (`49.000₫`); anything else — no symbol, no position,
// a position this build does not know — is the never-blank fallback of ADR-0322 decision 3: the ISO
// code before the amount with a space (`VND 49.000`).

/** Where a currency symbol goes, as `pos_proto::locale::SymbolPosition` writes it. */
export type SymbolPosition =
  | "SYMBOL_POSITION_UNSPECIFIED"
  | "SYMBOL_POSITION_BEFORE"
  | "SYMBOL_POSITION_BEFORE_SPACED"
  | "SYMBOL_POSITION_AFTER"
  | "SYMBOL_POSITION_AFTER_SPACED";

/** How a store writes a number and its money: the wire shape of `pos_proto::locale::NumberFormat`. */
export interface NumberFormat {
  /** Between the whole and the fraction. */
  decimal_separator: string;
  /** Between groups of digits. */
  group_separator: string;
  /** Digits per group, counted from the decimal mark. */
  digits_per_group: number;
  /** The symbol, such as `₫`. Absent: the ISO code before the amount. */
  currency_symbol?: string;
  /** A `SymbolPosition` token, or one from a newer build, which draws as the fallback. */
  symbol_position?: SymbolPosition | (string & {});
}

/** An amount: the wire shape of `pos_proto::Money`. */
export interface Money {
  /** The ISO 4217 code. */
  currency_code: string;
  /** An integer in the currency's minor unit. */
  amount_minor: number | bigint;
}

/** How a store writes money: its currency's decimals (ADR-0134) and its number format. */
export interface MoneyStyle {
  /** How many decimal places the currency has, or `null` while nobody has said. */
  exponent: number | null;
  /** The store's number format (ADR-0136). */
  format: NumberFormat;
}

/**
 * The amount as a signed number in the store's marks, with no currency: `-1.234,56`; or `—` where the
 * currency's decimals are not known, since any figure would be a guess out by a power of ten.
 */
export function formatNumber(
  amountMinor: number | bigint,
  exponent: number | null,
  format: NumberFormat,
): string;

/** Money as the store writes it: `49.000₫`, `$1,234.56`, or `JPY 1,000` with no symbol published. */
export function formatMoney(money: Money, style: MoneyStyle): string;
