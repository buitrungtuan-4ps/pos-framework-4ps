// Money as a person reads it, drawn once for the till, the console and the guest page (ADR-0322).
// Integer only, and the symbol comes from the published format: the whole account is in `money.d.ts`,
// because a guest's phone downloads this file and not that one.

/** @typedef {import("./money.js").NumberFormat} NumberFormat */
/** @typedef {import("./money.js").Money} Money */
/** @typedef {import("./money.js").MoneyStyle} MoneyStyle */

/**
 * The decimal digits of an integer amount, unsigned, and whether it was below zero.
 * @param {number | bigint} amountMinor
 * @returns {{ digits: string, negative: boolean }}
 */
function digitsOf(amountMinor) {
  if (typeof amountMinor === "bigint") {
    const negative = amountMinor < 0n;
    return { digits: (negative ? -amountMinor : amountMinor).toString(), negative };
  }
  if (!Number.isSafeInteger(amountMinor)) {
    // A fraction or an unsafe integer here is a bug upstream, and drawing it would print a figure
    // that is not the one on the bill.
    throw new RangeError(`amount_minor must be a safe integer, got ${String(amountMinor)}`);
  }
  const negative = amountMinor < 0;
  return { digits: String(negative ? -amountMinor : amountMinor), negative };
}

/**
 * `1234567` as `1,234,567`, or as `1.234.567` where that is how the store writes it.
 * @param {string} digits Decimal digits, no sign.
 * @param {NumberFormat} format
 * @returns {string}
 */
function group(digits, format) {
  // A group of no digits would never end; the edge refuses to publish one, and the guard is written
  // rather than assumed, as the receipt's `group_digits` writes it.
  const size = Math.max(1, Math.trunc(format.digits_per_group));
  let grouped = "";
  for (let index = 0; index < digits.length; index += 1) {
    if (index > 0 && (digits.length - index) % size === 0) {
      grouped += format.group_separator;
    }
    grouped += digits[index];
  }
  return grouped;
}

/**
 * The amount as a signed number in the store's marks, with no currency: `-1.234,56`.
 *
 * The part the receipt shares: `format_money` prints the ISO code, a space and exactly this.
 * @param {number | bigint} amountMinor An integer in the currency's minor unit.
 * @param {number | null} exponent How many decimal places the currency has.
 * @param {NumberFormat} format
 * @returns {string}
 */
export function formatNumber(amountMinor, exponent, format) {
  if (!Number.isInteger(exponent)) return "—";
  const { digits, negative } = digitsOf(amountMinor);
  const places = Math.max(0, Math.trunc(exponent));
  const padded = digits.padStart(places + 1, "0");
  const whole = group(padded.slice(0, padded.length - places), format);
  const body = places > 0 ? `${whole}${format.decimal_separator}${padded.slice(-places)}` : whole;
  return negative ? `-${body}` : body;
}

/**
 * Money as the store writes it: `49.000₫`, `$1,234.56`, or `JPY 1,000` where no symbol is published.
 *
 * The minus leads, before any symbol or code (`-49.000₫`, `-JPY 1,000`), as the till has drawn it.
 * @param {Money} money
 * @param {MoneyStyle} style
 * @returns {string}
 */
export function formatMoney(money, style) {
  const number = formatNumber(money.amount_minor, style.exponent, style.format);
  const negative = number.startsWith("-");
  const body = negative ? number.slice(1) : number;
  const sign = negative ? "-" : "";
  const symbol = style.format.currency_symbol?.trim();
  if (symbol) {
    switch (style.format.symbol_position) {
      case "SYMBOL_POSITION_BEFORE":
        return `${sign}${symbol}${body}`;
      case "SYMBOL_POSITION_BEFORE_SPACED":
        return `${sign}${symbol} ${body}`;
      case "SYMBOL_POSITION_AFTER":
        return `${sign}${body}${symbol}`;
      case "SYMBOL_POSITION_AFTER_SPACED":
        return `${sign}${body} ${symbol}`;
      default:
        break;
    }
  }
  // The never-blank fallback (ADR-0322 decision 3): what an older cloud, an older edge, or a pack
  // that chose no symbol leaves the store with.
  return `${sign}${money.currency_code} ${body}`;
}
