// `state/kitchen-writes.ts` (ADR-0196 decision 1): a guest order confirmed or refused leaves the
// queue at once and comes back where it stood when the edge refuses it or does not answer; a bump
// marks its lines made at once and, put back, unmarks only the lines it marked.

import { describe, expect, it, vi } from "vitest";

import { ApiError, api } from "../src/api/client";
import type { WaitingOrder } from "../src/api/schemas";
import { bump, confirmGuestOrder, recall, rejectGuestOrder, takeOff, type WaitingList } from "../src/state/kitchen-writes";
import { bumpedTickets, fold, state, updateStore } from "../src/state/store";

function queue(ids: readonly string[]): WaitingList & { held: () => string[] } {
  let orders: WaitingOrder[] | null = ids.map((order_id) => ({ order_id }) as WaitingOrder);
  return {
    get: () => orders,
    set: (next) => {
      orders = next;
    },
    held: () => (orders ?? []).map((order) => order.order_id),
  };
}

describe("a guest order answered from the queue", () => {
  it("leaves the queue at once, and its undo puts it back where it stood", () => {
    const list = queue(["a", "b", "c"]);
    const undo = takeOff(list, "b");
    expect(list.held()).toEqual(["a", "c"]);
    undo();
    expect(list.held()).toEqual(["a", "b", "c"]);
  });

  it("is not put back twice when a read brought it back first", () => {
    const list = queue(["a", "b"]);
    const undo = takeOff(list, "b");
    list.set([...(list.get() ?? []), { order_id: "b" } as WaitingOrder]);
    undo();
    expect(list.held()).toEqual(["a", "b"]);
  });

  it("comes back on a refusal, and nothing is read again", async () => {
    const list = queue(["a", "b"]);
    const reread = vi.fn();
    const refusal = new ApiError(409, "already answered", "TRANSITION_REFUSED");
    const send = vi.spyOn(api, "confirmOrder").mockImplementation(() => {
      expect(list.held()).toEqual(["a"]);
      return Promise.reject(refusal);
    });
    await expect(confirmGuestOrder(list, "b", reread)).rejects.toBe(refusal);
    expect(list.held()).toEqual(["a", "b"]);
    expect(reread).not.toHaveBeenCalled();
    expect(send).toHaveBeenCalledTimes(1);
    send.mockRestore();
  });

  it("comes back and is read again when no answer comes, never sent again", async () => {
    const list = queue(["a"]);
    const reread = vi.fn();
    const send = vi.spyOn(api, "rejectOrder").mockRejectedValue(new TypeError("network"));
    await expect(rejectGuestOrder(list, "a", "reason-1", reread)).rejects.toThrow();
    expect(list.held()).toEqual(["a"]);
    expect(reread).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledTimes(1);
    send.mockRestore();
  });
});

const AT = "2026-12-29T12:00:00Z";

describe("a bump", () => {
  it("marks its lines made at once, and its undo unmarks only the ones it marked", async () => {
    updateStore((draft) => {
      draft.bumped = { "line-1": AT };
    });
    const refusal = new ApiError(409, "not fired", "TRANSITION_REFUSED");
    const send = vi.spyOn(api, "bumpTicket").mockImplementation(() => {
      expect(state.bumped["line-2"]).toBe("");
      return Promise.reject(refusal);
    });
    await expect(bump("order-1", ["line-1", "line-2"], "station-1")).rejects.toBe(refusal);
    expect(state.bumped).toEqual({ "line-1": AT });
    send.mockRestore();
  });
});

describe("a bump taken by mistake", () => {
  const line = (orderLineId: string, stationId: string) =>
    ({ orderLineId, orderId: "order-1", stationId, name: orderLineId, state: "ORDER_LINE_STATE_FIRED" }) as (typeof state.lines)[string];
  const noon = Date.parse(AT);
  const given = (recallSeconds: number) =>
    updateStore((draft) => {
      draft.recallSeconds = recallSeconds;
      draft.kitchenOrders = { "order-1": true };
      draft.lines = { pizza: line("pizza", "grill"), tea: line("tea", "bar"), soup: line("soup", "grill") };
      // The pizza and the tea left with one tap, the soup eleven seconds later.
      draft.bumped = { pizza: AT, tea: AT, soup: "2026-12-29T12:00:11Z" };
    });
  const offered = (station: string, now: number) =>
    bumpedTickets(station, now).map((ticket) => [ticket.lineIds.join("+"), ticket.secondsLeft]);

  it("is offered by the tap, newest first, for the store's seconds and at its own station", () => {
    given(60);
    expect(offered("", noon + 20_000)).toEqual([["soup", 51], ["pizza+tea", 40]]);
    expect(offered("bar", noon + 20_000)).toEqual([["tea", 40]]);
    expect(offered("", noon + 60_000)).toEqual([["soup", 11]]);
    expect(offered("", noon - 1_000)).toEqual([["soup", 60], ["pizza+tea", 60]]);
    given(0);
    expect(offered("", noon)).toEqual([]);
  });

  it("is back on the tap, names the bump it undoes, and is off again when the edge refuses", async () => {
    given(60);
    const [, ticket] = bumpedTickets("", noon);
    if (ticket === undefined) throw new Error("two are offered");
    const refusal = new ApiError(409, "too late", "RECALL_TOO_LATE");
    const send = vi.spyOn(api, "recallTicket").mockImplementation((request) => {
      expect(request.bumped_time).toBe(AT);
      expect(Object.keys(state.bumped)).toEqual(["soup"]);
      return Promise.reject(refusal);
    });
    await expect(recall(ticket)).rejects.toBe(refusal);
    expect(state.bumped).toEqual({ pizza: AT, tea: AT, soup: "2026-12-29T12:00:11Z" });
    send.mockRestore();
  });

  it("comes back from another board with its note, and says when the rider was called", () => {
    given(60);
    fold({
      eventType: "kitchen.ticket.recalled",
      payload: { order_id: "order-1", order_line_ids: ["pizza"], notes: { pizza: "No peanuts" }, told_ready: true },
    });
    expect(state.bumped["pizza"]).toBeUndefined();
    expect(state.lines["pizza"]?.note).toBe("No peanuts");
    expect(state.toldReady["order-1"]).toBe(true);
  });
});
