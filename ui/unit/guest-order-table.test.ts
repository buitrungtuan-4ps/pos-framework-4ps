// A guest's QR order seats the table it names, and a refused one gives the table back, on every till
// that hears it (`src/state/slices/fold.ts`): the same as the edge's own projection, which a till
// reads when it reloads.

import { describe, expect, it } from "vitest";

import { fold, state } from "../src/state/store";

const send = (eventType: string, payload: Record<string, unknown>) => fold({ eventType, payload } as never);

describe("a guest's order at a table", () => {
  it("seats a free table as it arrives", () => {
    send("sales.order.opened", { order_id: "G1", table_id: "TG1", channel: "SALES_CHANNEL_QR" });
    expect(state.tableState["TG1"]).toBe("TABLE_STATE_OCCUPIED");
    expect(state.tableOrder["TG1"]).toBe("G1");
    expect(state.seatedAt["TG1"]).toBeDefined();
  });

  it("frees the table when staff refuse it", () => {
    send("sales.order.opened", { order_id: "G2", table_id: "TG2" });
    send("sales.order.rejected_by_staff", { order_id: "G2" });
    send("sales.order.closed", { order_id: "G2" });
    expect(state.tableState["TG2"]).toBe("TABLE_STATE_FREE");
    expect(state.tableOrder["TG2"]).toBeUndefined();
  });

  it("gives the table back to the order it held before", () => {
    send("sales.table.opened", { order_id: "W3", table_id: "TG3" });
    send("sales.order.opened", { order_id: "W3", table_id: "TG3" });
    const money = { currency_code: "VND", amount_minor: 1000 };
    send("sales.order_line.added", {
      order_line_id: "L3", order_id: "W3", menu_item_id: "M", display_name: "Pho",
      quantity: { milli: 1000 }, unit_price: money, line_total: money,
    });
    const seated = state.seatedAt["TG3"];
    send("sales.order.opened", { order_id: "G3", table_id: "TG3" });
    expect(state.tableOrder["TG3"]).toBe("G3");
    expect(state.seatedAt["TG3"]).toBe(seated);
    send("sales.order.rejected_by_staff", { order_id: "G3" });
    expect(state.tableOrder["TG3"]).toBe("W3");
    expect(state.tableState["TG3"]).toBe("TABLE_STATE_OCCUPIED");
  });

  it("leaves an order with no table off the floor", () => {
    const before = JSON.stringify([state.tableState, state.tableOrder]);
    send("sales.order.opened", { order_id: "C4" });
    send("sales.order.rejected_by_staff", { order_id: "C4" });
    expect(JSON.stringify([state.tableState, state.tableOrder])).toBe(before);
  });
});
