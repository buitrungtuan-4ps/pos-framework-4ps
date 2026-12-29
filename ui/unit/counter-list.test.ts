// The counter's list (`src/state/counter-list.ts`): read on opening, once for a burst of events about
// orders, and every 15 seconds; not under an order's pad; and kept when a read fails.

import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError, api } from "../src/api/client";
import type { CounterOrder } from "../src/api/schemas";
import { BURST_MS, REFRESH_MS, createCounterList } from "../src/state/counter-list";
import { fold } from "../src/state/store";

const order = (id: string) => ({ order_id: id }) as CounterOrder;
const event = (eventType: string) => fold({ eventType, payload: {} } as never);

function opened() {
  const [showing, setShowing] = createSignal(true);
  return createRoot((dispose) => ({ ...createCounterList(showing, () => undefined), setShowing, dispose }));
}

describe("the counter's list", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("is read once for a burst of events about orders, and not for any other event", async () => {
    const read = vi.spyOn(api, "openOrders").mockResolvedValue([order("o1")]);
    const list = opened();
    await vi.advanceTimersByTimeAsync(0);
    expect(read).toHaveBeenCalledTimes(1);
    event("cash.shift.opened");
    await vi.advanceTimersByTimeAsync(BURST_MS);
    expect(read).toHaveBeenCalledTimes(1);
    read.mockResolvedValue([order("o1"), order("o2")]);
    event("sales.order.opened");
    event("sales.order_line.added");
    event("billing.bill.settled");
    await vi.advanceTimersByTimeAsync(BURST_MS);
    expect(read).toHaveBeenCalledTimes(2);
    expect(list.orders()?.map((entry) => entry.order_id)).toEqual(["o1", "o2"]);
    list.dispose();
    await vi.advanceTimersByTimeAsync(REFRESH_MS * 2);
    expect(read).toHaveBeenCalledTimes(2);
  });

  it("is read every 15 seconds, except under an order's pad", async () => {
    const read = vi.spyOn(api, "openOrders").mockResolvedValue([]);
    const list = opened();
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(read).toHaveBeenCalledTimes(2);
    list.setShowing(false);
    event("sales.order.opened");
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(read).toHaveBeenCalledTimes(2);
    list.dispose();
  });

  it("keeps the last list when a read fails", async () => {
    const read = vi.spyOn(api, "openOrders").mockResolvedValue([order("o1")]);
    const list = opened();
    await vi.advanceTimersByTimeAsync(0);
    read.mockRejectedValue(new ApiError(500, "", undefined));
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(list.read.failure()).not.toBeNull();
    expect(list.orders()).toHaveLength(1);
    list.dispose();
  });
});
