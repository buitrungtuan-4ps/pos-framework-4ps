// The till draws money with the shared formatter (ADR-0322) and no logic of its own: the
// `formatMoney` its screens reach through `formatAmount` is the one in `packages/shared/format/`, so
// it draws every shared vector, and where a store has published no format yet it draws the ISO code
// rather than a symbol guessed from the currency.

import { describe, expect, it } from "vitest";

import * as shared from "../../packages/shared/format/money.js";
import vectorFile from "../../packages/shared/format/money-vectors.json";
import { FALLBACK_NUMBER_FORMAT, formatMoney, type NumberFormat } from "../src/lib/money";

interface Vector {
  name: string;
  currency_code: string;
  amount_minor: number;
  exponent: number;
  format: NumberFormat;
  expected: string;
}

const vectors = (vectorFile as { vectors: Vector[] }).vectors;

describe("the till's money", () => {
  it("is the shared formatter, not a copy of it", () => {
    expect(formatMoney).toBe(shared.formatMoney);
  });

  for (const vector of vectors) {
    it(`draws the shared vector: ${vector.name}`, () => {
      const style = { exponent: vector.exponent, format: vector.format };
      const amount = { currency_code: vector.currency_code, amount_minor: vector.amount_minor };
      expect(formatMoney(amount, style)).toBe(vector.expected);
    });
  }

  it("draws the ISO code before a store's format has synced, whatever the currency", () => {
    const style = { exponent: 0, format: FALLBACK_NUMBER_FORMAT };
    expect(formatMoney({ currency_code: "VND", amount_minor: 49_000 }, style)).toBe("VND 49,000");
    expect(formatMoney({ currency_code: "JPY", amount_minor: -1_250 }, style)).toBe("-JPY 1,250");
  });
});
