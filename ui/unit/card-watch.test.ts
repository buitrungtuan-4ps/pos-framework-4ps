// `state/card-watch.ts` (ADR-0353 decision 9): a card being asked for is read again until it is not,
// through a read that fails, and stops when the screen has moved on.

import { beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "../src/api/client";

type Read = "asked" | "unknown" | "gone" | "down";
let reads: Read[] = [];

vi.mock("../src/api/client", async (actual) => ({
  ...(await actual<typeof import("../src/api/client")>()),
  api: {
    parkedCard: async () => {
      const read = reads.shift() ?? "gone";
      if (read === "gone") throw new ApiError(404, "", null);
      if (read === "down") throw new TypeError("Failed to fetch");
      return {
        payment_id: "p1",
        outcome: read === "asked" ? "PAYMENT_OUTCOME_REQUESTED" : "PAYMENT_OUTCOME_UNKNOWN",
      };
    },
  },
}));

const { watchCard } = await import("../src/state/card-watch");

let asked = 0;
let waits = 0;
const watch = (wanted: () => boolean = () => true) =>
  watchCard("b1", () => (asked += 1), wanted, async () => {
    waits += 1;
  });

beforeEach(() => {
  asked = 0;
  waits = 0;
});

describe("a card the terminal is asked for", () => {
  it("is watched until it no longer holds its bill, through a read that fails", async () => {
    reads = ["asked", "down", "asked", "gone"];
    expect(await watch()).toBe("ended");
    expect([asked, waits]).toEqual([2, 3]);
  });

  it("is held for a person when its result is not known", async () => {
    reads = ["asked", "unknown"];
    expect(await watch()).toEqual({ held: "p1" });
  });

  it("is not waited for when nothing was read of it", async () => {
    reads = ["down"];
    expect(await watch()).toBe("unread");
    expect(waits).toBe(0);
  });

  it("is let go when the screen moves on", async () => {
    reads = ["asked", "asked", "gone"];
    expect(await watch(() => waits < 2)).toBeNull();
  });
});
