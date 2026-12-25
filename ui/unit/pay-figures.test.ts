// `state/pay-figures.ts`: the pay screen's arithmetic, moved out of `screens/Pay.tsx` unchanged.
// An even split's shares add up to what is left and differ by at most one minor unit (ADR-0028), a
// split by seat covers exactly the bill's lines, and the tip keys snap to the cash increment only
// where the snap leaves every key spendable and distinct.

import { describe, expect, it } from "vitest";

import type { CheckResponse, VoidBillResponse } from "../src/api/schemas";
import {
  distinctAndSpendable,
  givenBackLine,
  receiptPrintKey,
  reduced,
  seatPartition,
  shareOf,
  spendableTipKeys,
} from "../src/state/pay-figures";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });

describe("shareOf", () => {
  it("rounds each share up and leaves the last guest what remains", () => {
    // 100,000 three ways: 33,334, then 66,666 two ways is 33,333 each.
    expect(shareOf(100_000, 3)).toBe(33_334);
    expect(shareOf(100_000 - 33_334, 2)).toBe(33_333);
    expect(shareOf(33_333, 1)).toBe(33_333);
  });

  it("splits an even amount exactly, and the last share is the rest", () => {
    expect(shareOf(90_000, 3)).toBe(30_000);
    expect(shareOf(12_345, 0)).toBe(12_345);
  });
});

describe("seatPartition", () => {
  it("groups lines by seat in seat order, the table's own and unknown lines last", () => {
    const seatOf = new Map<string, number | undefined>([
      ["a", 2],
      ["b", 1],
      ["c", undefined],
      ["d", 2],
    ]);
    expect(seatPartition(["a", "b", "c", "d", "e"], seatOf)).toEqual([["b"], ["a", "d"], ["c", "e"]]);
  });

  it("proposes nothing when every line is on one seat", () => {
    expect(seatPartition(["a", "b"], new Map([["a", 1], ["b", 1]]))).toBeNull();
    expect(seatPartition(["a"], new Map())).toBeNull();
  });
});

describe("tip keys", () => {
  it("offers only keys that are positive and distinct", () => {
    expect(distinctAndSpendable([5_000, 10_000, 15_000])).toBe(true);
    expect(distinctAndSpendable([0, 1_000, 2_000])).toBe(false);
    expect(distinctAndSpendable([1_000, 2_000, 1_000])).toBe(false);
  });

  it("keeps the exact shares where the store does not round its cash", () => {
    expect(spendableTipKeys([15_237, 30_473, 45_710], null)).toEqual([15_237, 30_473, 45_710]);
  });

  it("snaps to the increment, and stands down where the snap collapses the row", () => {
    expect(spendableTipKeys([15_237, 30_473, 45_710], 1_000)).toEqual([15_000, 30_000, 46_000]);
    expect(spendableTipKeys([400, 800, 1_200], 1_000)).toEqual([400, 800, 1_200]);
  });
});

describe("what the screen says", () => {
  it("calls a bill reduced only with a discount or a comp on it", () => {
    const totals = (discount: number, comp: number) =>
      ({ discount_total: vnd(discount), comp_total: vnd(comp) }) as unknown as CheckResponse;
    expect(reduced(totals(0, 0))).toBe(false);
    expect(reduced(totals(1_000, 0))).toBe(true);
    expect(reduced(totals(0, 1_000))).toBe(true);
  });

  it("says nothing was given back by a void of an unpaid bill", () => {
    expect(givenBackLine({} as VoidBillResponse)).toBeNull();
    expect(givenBackLine({ cash_returned: vnd(0), other_reversed: vnd(0) } as VoidBillResponse)).toBeNull();
    expect(givenBackLine({ cash_returned: vnd(50_000) } as VoidBillResponse)).toEqual(expect.any(String));
  });

  it("falls back to the printing wording for an edge that says nothing of the receipt", () => {
    expect(receiptPrintKey(undefined)).toBe("pay.printing");
    expect(receiptPrintKey("PRINTED")).toBe("pay.printed");
  });
});
