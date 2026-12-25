// The types of `money.js`, for the two TypeScript front ends (ADR-0322). The module's JSDoc is the
// source; this file says the same thing in the form `tsc` reads without `allowJs`.

/** Where a currency symbol goes, as `pos_proto::locale::SymbolPosition` writes it. */
export type SymbolPosition =
  | "SYMBOL_POSITION_UNSPECIFIED"
  | "SYMBOL_POSITION_BEFORE"
  | "SYMBOL_POSITION_BEFORE_SPACED"
  | "SYMBOL_POSITION_AFTER"
  | "SYMBOL_POSITION_AFTER_SPACED";

/** How a store writes a number and its money: the wire shape of `pos_proto::locale::NumberFormat`. */
export interface NumberFormat {
  decimal_separator: string;
  group_separator: string;
  digits_per_group: number;
  /** The symbol, such as `₫`. Absent: the ISO code before the amount. */
  currency_symbol?: string;
  /** A `SymbolPosition` token, or one from a newer build, which draws as the fallback. */
  symbol_position?: SymbolPosition | (string & {});
}

/** An amount: the wire shape of `pos_proto::Money`. */
export interface Money {
  currency_code: string;
  amount_minor: number | bigint;
}

/** How a store writes money: its currency's decimals (ADR-0134) and its number format. */
export interface MoneyStyle {
  exponent: number;
  format: NumberFormat;
}

/** The amount as a signed number in the store's marks, with no currency: `-1.234,56`. */
export function formatNumber(
  amountMinor: number | bigint,
  exponent: number,
  format: NumberFormat,
): string;

/** Money as the store writes it: `49.000₫`, `$1,234.56`, or `JPY 1,000` with no symbol published. */
export function formatMoney(money: Money, style: MoneyStyle): string;
