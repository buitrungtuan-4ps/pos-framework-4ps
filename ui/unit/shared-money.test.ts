// `packages/shared/format/money.js` (ADR-0322): money drawn from the integer's digits in the store's
// published marks, with the symbol where the store's number format puts it and the ISO code where it
// names none. The vectors are the ones the receipt's Rust test reads too
// (`crates/pos-edge-printing/src/printing/tests/money_vectors.rs`), so the screen and the paper
// cannot drift apart in their digits, marks or groups.

import { describe, expect, it } from "vitest";

import {
  formatMoney,
  formatNumber,
  type NumberFormat,
} from "../../packages/shared/format/money.js";
import vectorFile from "../../packages/shared/format/money-vectors.json";

interface Vector {
  name: string;
  currency_code: string;
  amount_minor: number;
  exponent: number;
  format: NumberFormat;
  expected: string;
  expected_number: string;
}

const vectors = (vectorFile as { vectors: Vector[] }).vectors;

describe("the shared money vectors", () => {
  it("has vectors to check", () => {
    expect(vectors.length).toBeGreaterThan(0);
  });

  for (const vector of vectors) {
    it(vector.name, () => {
      const style = { exponent: vector.exponent, format: vector.format };
      expect(
        formatMoney({ currency_code: vector.currency_code, amount_minor: vector.amount_minor }, style),
      ).toBe(vector.expected);
      expect(formatNumber(vector.amount_minor, vector.exponent, vector.format)).toBe(
        vector.expected_number,
      );
    });
  }
});

describe("formatMoney", () => {
  const vietnam: NumberFormat = {
    decimal_separator: ",",
    group_separator: ".",
    digits_per_group: 3,
    currency_symbol: "₫",
    symbol_position: "SYMBOL_POSITION_AFTER",
  };

  it("takes an amount past the safe-integer range as a bigint, still from its digits", () => {
    expect(
      formatMoney(
        { currency_code: "VND", amount_minor: 9_223_372_036_854_775_807n },
        { exponent: 0, format: vietnam },
      ),
    ).toBe("9.223.372.036.854.775.807₫");
    expect(formatNumber(-12_345n, 2, vietnam)).toBe("-123,45");
  });

  it("refuses a fraction or an unsafe number rather than drawing a figure that is not the bill's", () => {
    const style = { exponent: 0, format: vietnam };
    expect(() => formatMoney({ currency_code: "VND", amount_minor: 49_000.5 }, style)).toThrow(
      RangeError,
    );
    expect(() =>
      formatMoney({ currency_code: "VND", amount_minor: Number.MAX_SAFE_INTEGER + 2 }, style),
    ).toThrow(RangeError);
  });

  it("never infers a symbol from the currency code", () => {
    const marksOnly: NumberFormat = {
      decimal_separator: ",",
      group_separator: ".",
      digits_per_group: 3,
    };
    expect(formatMoney({ currency_code: "VND", amount_minor: 49_000 }, { exponent: 0, format: marksOnly })).toBe(
      "VND 49.000",
    );
  });

  it("draws a blank symbol as the ISO code", () => {
    const blank: NumberFormat = { ...vietnam, currency_symbol: "  " };
    expect(formatMoney({ currency_code: "VND", amount_minor: 49_000 }, { exponent: 0, format: blank })).toBe(
      "VND 49.000",
    );
  });
});
