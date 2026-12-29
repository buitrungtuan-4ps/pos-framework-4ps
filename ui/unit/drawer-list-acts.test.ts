// `state/drawer-list-acts.ts` (ADR-0167, ADR-0204): how a re-read of the store's drawers says what
// came of starting, counting or closing a drawer from the list when the edge did not answer.

import { createRoot } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });
type Listed = { terminal_device_id: string; shift: { shift_id: string; state: string } | null; default_float: ReturnType<typeof vnd> };
let drawers: Listed[] = [];
/** What each send of an opening is answered with, in turn. */
let openings: Error[] = [];

vi.mock("../src/api/client", async (actual) => ({
  ...(await actual<typeof import("../src/api/client")>()),
  api: {
    drawers: async () => ({ drawer_model: "DRAWER_MODEL_PER_TERMINAL", drawers }),
    currentShift: async () => null,
    openShift: async () => {
      throw openings.shift() ?? new Error("no more answers");
    },
  },
}));

const { ApiError } = await import("../src/api/client");
const { recheckClosedDrawers, recheckCountedDrawer, recheckStarted, useDrawerListAct } = await import("../src/state/drawer-list-acts");

const drawer = (till: string, shift: Listed["shift"]): Listed => ({ terminal_device_id: till, shift, default_float: vnd(0) });

beforeEach(() => {
  drawers = [];
});

describe("an act on the drawer list with no answer", () => {
  it("is a start made once the till's drawer has an open shift", async () => {
    drawers = [drawer("bar", null)];
    expect(await recheckStarted("bar", "Bar till")).toHaveProperty("refused");
    drawers = [drawer("bar", { shift_id: "s1", state: "SHIFT_STATE_OPEN" })];
    expect(await recheckStarted("bar", "Bar till")).toEqual({ committed: { started: "Bar till" } });
  });
  it("is a count made once that shift reads counted", async () => {
    drawers = [drawer("bar", { shift_id: "s1", state: "SHIFT_STATE_OPEN" })];
    expect(await recheckCountedDrawer("s1", "Bar till")).toHaveProperty("refused");
    drawers = [drawer("bar", { shift_id: "s1", state: "SHIFT_STATE_COUNTED" })];
    expect(await recheckCountedDrawer("s1", "Bar till")).toEqual({ committed: { counted: "Bar till" } });
  });
  it("is a close made only once none of its shifts is still listed", async () => {
    drawers = [drawer("bar", null), drawer("counter", { shift_id: "s2", state: "SHIFT_STATE_COUNTED" })];
    expect(await recheckClosedDrawers(["s1", "s2"])).toHaveProperty("refused");
    drawers = [drawer("bar", null), drawer("counter", null)];
    expect(await recheckClosedDrawers(["s1", "s2"])).toEqual({ committed: { closedRead: true } });
  });
});

describe("an act on the drawer list left unanswered", () => {
  afterEach(() => void vi.useRealTimers());

  it("is picked up by the list opened again, which knows what it was", async () => {
    vi.useFakeTimers();
    openings = [new TypeError("network"), new ApiError(409, "", "REQUEST_DONE_ANSWER_NOT_KEPT")];
    const list = () =>
      createRoot((leave) => {
        const done = vi.fn();
        return { act: useDrawerListAct(done, {}), done, leave };
      });
    const first = list();
    await first.act.start("bar", "Bar till", 100_000);
    expect(first.act.pending()).toEqual({ act: "open", phase: "checking" });
    first.leave();

    drawers = [drawer("bar", { shift_id: "s1", state: "SHIFT_STATE_OPEN" })];
    const second = list();
    expect(second.act.pending()).toEqual({ act: "open", phase: "checking" });
    await vi.advanceTimersByTimeAsync(2_000);
    expect(second.done).toHaveBeenCalledWith({ started: "Bar till" }, expect.anything());
    expect(second.act.pending()).toBeNull();
  });
});
