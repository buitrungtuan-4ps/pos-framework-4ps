// A discount is typed in whole units of the store's currency, as every amount on the till is: "100" in a
// two-decimal currency takes 100.00 off the bill, never 1.00.

import { createRoot } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { api } from "../src/api/client";
import type { LocaleResponse } from "../src/api/schemas";
import { useDiscount } from "../src/components/DiscountPanel";
import { aboveHeadroom, offersHeadroom, wholeHeadroom } from "../src/lib/discount-headroom";
import { parseWhole } from "../src/lib/money";
import { applyLocale } from "../src/state/store";

const RUPEES = { currency_code: "INR", currency_exponent: 2, cash_denominations: [], cash_rounding_increment: 100 };

/** What the till sends the store server for "100" typed in a store of this currency. */
async function sentFor(locale: object, currency: string): Promise<unknown> {
  applyLocale(locale as unknown as LocaleResponse);
  vi.spyOn(api, "billCheck").mockResolvedValue({ discount_total: { amount_minor: 0, currency_code: currency } } as never);
  const send = vi.spyOn(api, "discountBill").mockResolvedValue({} as never);
  await createRoot(async (dispose) => {
    const discount = useDiscount({
      billId: () => `bill-in-${currency}`,
      currency: () => currency,
      approver: { typed: () => true, code: () => "", pin: () => "", approval: () => ({ approver_code: "0000", approver_pin: "0000" }), clear: () => undefined } as never,
      report: () => undefined,
      onApplied: () => undefined,
      discounted: () => 0,
    });
    discount.setText("100");
    discount.discountReason("REASON");
    await vi.waitFor(() => expect(send).toHaveBeenCalled());
    dispose();
  });
  return (send.mock.calls[0]?.[1] as { amount?: unknown }).amount;
}

afterEach(() => vi.restoreAllMocks());

describe("a typed discount", () => {
  it("is sent in the currency's minor units", async () => {
    expect(await sentFor(RUPEES, "INR")).toEqual({ currency_code: "INR", amount_minor: 10_000 });
    vi.restoreAllMocks();
    expect(await sentFor({ ...RUPEES, currency_code: "VND", currency_exponent: 0 }, "VND")).toEqual({
      currency_code: "VND",
      amount_minor: 100,
    });
  });

  it("is offered what is left in whole units, and nothing when less than one is left", () => {
    expect(wholeHeadroom(5_050, 100)).toBe(5_000);
    expect(wholeHeadroom(5_050, 1)).toBe(5_050);
    expect(wholeHeadroom(5_050, null)).toBeNull();
    expect(offersHeadroom(6_000, wholeHeadroom(99, 100))).toBe(false);
    expect(aboveHeadroom(5_000, wholeHeadroom(5_050, 100))).toBe(false);
  });
});

it("a typed amount with decimals is refused, not read without its point", () => {
  for (const text of ["100.50", "100,5", "5.", "1.0000"]) {
    expect(parseWhole(text, 2)).toBeNull();
  }
  expect(parseWhole("1,00,000", 2)).toBe(10_000_000);
  expect(parseWhole("100.000", 0)).toBe(100_000);
  expect(parseWhole("100 000", 0)).toBe(100_000);
});
