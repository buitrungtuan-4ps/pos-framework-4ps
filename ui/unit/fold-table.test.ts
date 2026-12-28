// The fan-out fold looks each event up by its type (`src/state/slices/fold.ts`): a type it does not
// fold changes nothing, even one named like a property every object has.

import { describe, expect, it } from "vitest";

import { fold, state } from "../src/state/store";

describe("the fan-out fold", () => {
  it("changes nothing for a type it does not fold", () => {
    const before = JSON.stringify(state);
    for (const eventType of ["constructor", "toString", "__proto__", "sales.unknown"]) {
      expect(() => fold({ eventType, payload: { table_id: "T1" } } as never)).not.toThrow();
    }
    expect(JSON.stringify(state)).toBe(before);
  });

  it("folds a type it knows", () => {
    fold({ eventType: "sales.table.closed", payload: { table_id: "T-fold-1" } } as never);
    expect(state.tableState["T-fold-1"]).toBe("TABLE_STATE_FREE");
  });
});
