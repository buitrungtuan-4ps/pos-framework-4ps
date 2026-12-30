// A currency whose decimals nobody has said yet (ADR-0134): the till guesses none. Its figures are drawn
// without a number and a typed one is refused, until the store server's locale answer says.

import { expect, it } from "vitest";

import { FALLBACK_NUMBER_FORMAT, fallbackExponent, formatMoney, parseWhole } from "../src/lib/money";

it("has no decimals assumed for it, drawn or typed", () => {
  expect(fallbackExponent("THB")).toBeNull();
  const style = { exponent: fallbackExponent("THB"), format: FALLBACK_NUMBER_FORMAT };
  expect(formatMoney({ currency_code: "THB", amount_minor: 12_000 }, style)).toBe("THB —");
  expect(parseWhole("120", fallbackExponent("THB"))).toBeNull();
});

it("leaves the currencies the till names as they were", () => {
  expect(fallbackExponent("VND")).toBe(0);
  expect(parseWhole("120", fallbackExponent("INR"))).toBe(12_000);
});
