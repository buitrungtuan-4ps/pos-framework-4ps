// `state/settle-act.ts`: the receipt line never makes up a receipt number (a fiscal fact), a store
// that takes payment only against a fresh check refuses one before it is sent (ADR-0218), and a
// settle goes back to the floor only when the pay screen has nothing left to say (ADR-0339).

import { afterEach, describe, expect, it } from "vitest";

import type { BillResponse, MenuResponse } from "../src/api/schemas";
import { receiptLine, settleRefusal, settledQuietly } from "../src/state/settle-act";
import { applyMenu } from "../src/state/store";

/** The menu read of a store with nothing on it, saying whether a check comes before payment. */
function menu(checkBeforePayment: boolean): MenuResponse {
  return {
    items: [],
    modifier_groups: [],
    courses: [],
    currency: "VND",
    check_before_payment: checkBeforePayment,
  } as unknown as MenuResponse;
}

const cash = [
  {
    method: "PAYMENT_METHOD_CASH",
    tendered: { currency_code: "VND", amount_minor: 100_000 },
    applied_to_bill: { currency_code: "VND", amount_minor: 100_000 },
  },
];
const printed = (stale: boolean) => ({
  copy: 1,
  printed_time: "2026-11-18T08:00:00Z",
  stale,
  total_due: { currency_code: "VND", amount_minor: 100_000 },
});

afterEach(() => applyMenu(menu(false)));

describe("a check before payment", () => {
  it("is not asked for until the store asks for it", () => {
    applyMenu(menu(false));
    expect(settleRefusal(cash, 100_000)).toBeNull();
  });

  it("refuses a payment with no check, or a stale one, once the store asks for it", () => {
    applyMenu(menu(true));
    expect(settleRefusal(cash, 100_000)).toMatch(/check/i);
    expect(settleRefusal(cash, 100_000, printed(true))).toMatch(/check/i);
    expect(settleRefusal(cash, 100_000, printed(false))).toBeNull();
  });
});

describe("the settled panel's receipt line", () => {
  it("names the receipt the edge gave", () => {
    expect(receiptLine({ bill_id: "b", state: "BILL_STATE_SETTLED", print_receipt: true, receipt_number: 42 })).toContain(
      "42",
    );
  });

  it("says the number could not be read, never shows 0, when a re-read found no receipt", () => {
    const line = receiptLine({ bill_id: "b", state: "BILL_STATE_SETTLED", print_receipt: false });
    expect(line).toContain("could not be read");
    expect(line).not.toMatch(/#\s*0\b/);
  });
});

/** A bill as a settle answers with it: numbered, its receipt printed, no cash taken. */
function bill(over: Partial<BillResponse> = {}): BillResponse {
  return { bill_id: "b1", state: "BILL_STATE_SETTLED", print_receipt: true, receipt_number: 42, receipt_print: "PRINTED", ...over } as BillResponse;
}

describe("a settle with nothing left to say (ADR-0339)", () => {
  it("is exact cash, a card or a transfer on a table with no other bill", () => {
    expect(settledQuietly(bill(), 0, false)).toBe(true);
    expect(settledQuietly(bill({ drawer_open: "OPENED" }), 0, false)).toBe(true);
    expect(settledQuietly(bill({ drawer_open: "NO_DRAWER" }), 0, false)).toBe(true);
  });

  it("is not one with change to hand back, however little", () => {
    expect(settledQuietly(bill(), 1, false)).toBe(false);
  });

  it("is not one that leaves another bill open on the table", () => {
    expect(settledQuietly(bill(), 0, true)).toBe(false);
  });

  it("takes a store that asks for no receipt, has no printer, or prints through another device as ordinary", () => {
    expect(settledQuietly(bill({ print_receipt: false, receipt_print: undefined }), 0, false)).toBe(true);
    expect(settledQuietly(bill({ receipt_print: "NO_PRINTER" }), 0, false)).toBe(true);
    expect(settledQuietly(bill({ receipt_print: "QUEUED_TO_AGENT" }), 0, false)).toBe(true);
  });

  it("is not one whose receipt should have printed and did not, a failure newer than this app included", () => {
    for (const outcome of ["PRINTER_UNAVAILABLE", "UNPRINTABLE_TEXT", "PRINT_AGENT_UNAVAILABLE", "PRINT_QUEUE_FULL", "SOMETHING_NEWER"]) {
      expect(settledQuietly(bill({ receipt_print: outcome }), 0, false)).toBe(false);
    }
  });

  it("is not one whose drawer did not open, or whose receipt number could not be read", () => {
    expect(settledQuietly(bill({ drawer_open: "DRAWER_UNAVAILABLE" }), 0, false)).toBe(false);
    expect(settledQuietly(bill({ receipt_number: undefined }), 0, false)).toBe(false);
  });
});
