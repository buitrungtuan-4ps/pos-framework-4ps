// `state/custom-data.ts`: the running package's data part, read again, keeps the objects already
// shown. The till applies it from its snapshot and again when the edge answers; each answer parses
// into new objects, and the records form lists its inputs by object, so a re-read rebuilt them and a
// value typed in that instant was lost (a CI replay, 2026-12-22: Save enabled with no consent asked).

import { describe, expect, it } from "vitest";

import { applyCustomData, customData } from "../src/state/custom-data";

const answer = (label: string) => ({
  running: {
    data: {
      object_types: [{ object_type_id: "01FAKEOBJECTTYPE0000000000", label_key: label, fields: [] }],
    },
  },
});

describe("the package's data part", () => {
  it("keeps its objects when the same data is read again", () => {
    applyCustomData(answer("records.kind.reservation"));
    const shown = customData();
    applyCustomData(answer("records.kind.reservation"));
    expect(customData()).toBe(shown);
  });

  it("takes new data when it changes", () => {
    applyCustomData(answer("records.kind.reservation"));
    const shown = customData();
    applyCustomData(answer("records.kind.visit"));
    expect(customData()).not.toBe(shown);
    expect(customData().object_types?.[0]?.label_key).toBe("records.kind.visit");
  });
});
