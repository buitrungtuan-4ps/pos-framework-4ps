// The live read keeps each line's object when it already holds the line. The order screen lists a
// table's lines by object (`<For>`), so a read that replaced every line rebuilt every row and closed
// whatever a row had open: a reprice keypad mid-entry, found in CI once the debug edge answered
// faster (replay "a line is repriced before the bill opens…", job 158341596348).

import { describe, expect, it } from "vitest";

import { applyLiveOrders, state } from "../src/state/store";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });

const read = (lineTotal: number, extra: Record<string, unknown> = {}) => ({
  orders: [
    {
      order_id: "01FAKEORDER000000000000000",
      table_id: "TKEPT",
      open_bill_ids: [],
      lines: [
        {
          order_line_id: "01FAKELINE0000000000000000",
          display_name: "Garden salad",
          quantity: { milli: 1000 },
          line_total: vnd(lineTotal),
          state: "ORDER_LINE_STATE_ADDED",
          ...extra,
        },
      ],
    },
  ] as never,
  kitchen: null,
  opensBefore: 0,
});

describe("a line the live read answers again", () => {
  it("keeps the object the screen lists it by", () => {
    applyLiveOrders(read(89_000));
    const shown = state.lines["01FAKELINE0000000000000000"];
    applyLiveOrders(read(89_000));
    expect(state.lines["01FAKELINE0000000000000000"]).toBe(shown);
  });

  it("still takes what changed, and drops what the read no longer carries", () => {
    applyLiveOrders(read(89_000, { seat: 2 }));
    applyLiveOrders(read(50_000));
    const line = state.lines["01FAKELINE0000000000000000"];
    expect(line?.lineTotal.amount_minor).toBe(50_000);
    expect(line?.seat).toBeUndefined();
  });
});
