// A till that reloads reads each table's guest count with what is open (`guest_count` on
// `GET /api/orders/live`), as it hears it from a seat on the live link (`state/flows.ts`).

import { describe, expect, it } from "vitest";

import { guestsOf } from "../src/state/flows";
import { applyFloor, applyLiveOrders } from "../src/state/store";

const order = (orderId: string, tableId: string, guestCount?: number) => ({
  order_id: orderId,
  table_id: tableId,
  open_bill_ids: [],
  lines: [],
  ...(guestCount === undefined ? {} : { guest_count: guestCount }),
});

describe("the live read", () => {
  it("records each table's count, and a table seated without one as not given", () => {
    applyLiveOrders({
      orders: [order("O1", "T1", 4), order("O2", "T2")] as never,
      kitchen: null,
      opensBefore: 0,
    });
    expect(guestsOf("T1")).toBe(4);
    expect(guestsOf("T2")).toBe("skipped");
    expect(guestsOf("T3")).toBeUndefined();
  });
});

describe("the floor read", () => {
  const floor = (extra: object) =>
    ({
      floor: { areas: [{ area_id: "A", name: "Hall", tables: [{ table_id: "F1", label: "1" }, { table_id: "F2", label: "2" }, { table_id: "F3", label: "3" }] }] },
      stations: { stations: [] },
      table_states: { F1: "TABLE_STATE_OCCUPIED", F2: "TABLE_STATE_OCCUPIED" },
      ...extra,
    }) as never;

  it("records each seated table's count, and one seated without a count as not given", () => {
    applyFloor(floor({ seated_times: { F1: "2026-12-23T10:00:00Z", F2: "2026-12-23T10:05:00Z" }, guest_counts: { F1: 3 } }));
    expect(guestsOf("F1")).toBe(3);
    // Seated with nothing ordered and no count: the live read cannot say so, the floor read does.
    expect(guestsOf("F2")).toBe("skipped");
    expect(guestsOf("F3")).toBeUndefined();
  });

  it("leaves what the till knows when the edge sends no counts", () => {
    applyFloor(floor({ seated_times: { F3: "2026-12-23T10:00:00Z" } }));
    expect(guestsOf("F3")).toBeUndefined();
  });
});
