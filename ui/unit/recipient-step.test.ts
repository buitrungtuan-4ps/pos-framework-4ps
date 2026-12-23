import { describe, expect, it } from "vitest";

import { recipientStep } from "../src/state/recipient";

describe("recipientStep", () => {
  it("empties and reads once for a new order that shows", () => {
    const first = recipientStep({ orderId: null, read: false }, true, "A");
    expect(first).toEqual({ hold: { orderId: "A", read: true }, clear: true, fetch: true });
  });

  it("keeps what was typed when the card hides and shows again for the same order", () => {
    const shown = recipientStep({ orderId: null, read: false }, true, "A").hold;
    const hidden = recipientStep(shown, false, "A");
    expect(hidden.clear).toBe(false);
    expect(hidden.fetch).toBe(false);
    const again = recipientStep(hidden.hold, true, "A");
    expect(again.clear).toBe(false);
    expect(again.fetch).toBe(false);
  });

  it("reads when the order first shows after starting hidden", () => {
    const hidden = recipientStep({ orderId: null, read: false }, false, "A");
    expect(hidden).toEqual({ hold: { orderId: "A", read: false }, clear: true, fetch: false });
    expect(recipientStep(hidden.hold, true, "A").fetch).toBe(true);
  });

  it("empties and reads again for another order", () => {
    const shown = recipientStep({ orderId: null, read: false }, true, "A").hold;
    expect(recipientStep(shown, true, "B")).toEqual({ hold: { orderId: "B", read: true }, clear: true, fetch: true });
  });
});
