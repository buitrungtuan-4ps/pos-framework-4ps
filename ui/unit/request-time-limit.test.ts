// Every request to the edge has a time limit (`api/client.ts`). A store server that loses its power
// closes no connection, so without one a payment stayed "sending" for as long as the browser waited
// and ADR-0204's re-checks never began.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { api, ApiError, cardAnswerWaitIs, READ_LIMIT_MS, revalidate, SLOW_WRITE_LIMIT_MS, WRITE_LIMIT_MS } from "../src/api/client";
import { readStoreTrust } from "../src/lib/store-lan-tls";
import { isRefusal } from "../src/state/money-act";
import { takeSession } from "../src/state/session";

let limits: number[] = [];
let running: AbortController[] = [];

/** An edge that is gone: a request ends only when its own signal gives it up. */
const gone = (_: string, init?: RequestInit) =>
  new Promise<Response>((_resolve, reject) => {
    init?.signal?.addEventListener("abort", () => reject(init.signal?.reason as Error));
  });

beforeEach(() => {
  limits = [];
  running = [];
  vi.stubGlobal("fetch", gone);
  vi.spyOn(AbortSignal, "timeout").mockImplementation((ms) => {
    limits.push(ms);
    const controller = new AbortController();
    running.push(controller);
    return controller.signal;
  });
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Sends `request`, lets its limit pass, and answers what came of it. */
async function outcome(request: () => Promise<unknown>): Promise<unknown> {
  const sent = request().catch((caught: unknown) => caught);
  for (const controller of running) controller.abort(new DOMException("timed out", "TimeoutError"));
  return Promise.race([sent, new Promise((resolve) => setTimeout(() => resolve("still waiting"), 50))]);
}

describe("a request to a store server that is gone", () => {
  it.each([
    ["a read", READ_LIMIT_MS, () => api.sync()],
    ["a read the engine revalidates", READ_LIMIT_MS, () => revalidate("/api/floor", null)],
    ["a write", WRITE_LIMIT_MS, () => api.cleanTable("t1")],
    ["a sign-in", WRITE_LIMIT_MS, () => api.signIn("1", "2")],
    ["a sign-out", WRITE_LIMIT_MS, () => api.signOut()],
    ["an activation", SLOW_WRITE_LIMIT_MS, () => api.activate("code")],
    ["a parked card being resolved", SLOW_WRITE_LIMIT_MS, () => api.resolveCard("b1", "p1", {} as never)],
    ["a look at a parked card", READ_LIMIT_MS, () => api.parkedCard("b1")],
  ])("gives up %s at its limit, as no answer", async (_name, limit, request) => {
    const caught = await outcome(request);
    expect(limits).toEqual([limit]);
    expect(caught).toBeInstanceOf(DOMException);
    expect(caught).not.toBeInstanceOf(ApiError);
    expect(isRefusal(caught)).toBe(false);
  });

  it("does not hold the start of the till, which reads how it may be trusted first", async () => {
    expect(await outcome(() => readStoreTrust())).toBeNull();
    expect(limits).toEqual([READ_LIMIT_MS]);
  });

  it("waits for a card's guest just past what the store gives its terminal, as it is set now", async () => {
    await outcome(() => api.takeCard("b1", {} as never));
    for (const seconds of [30, 300]) {
      cardAnswerWaitIs(seconds);
      await outcome(() => api.takeCard("b1", {} as never));
    }
    expect(limits, "before the store has said: the longest it may set").toEqual([315_000, 45_000, 315_000]);
  });

  it("learns the wait from the session read", async () => {
    takeSession({ signed_in: false, lease_standing: "active", card_answer_wait_seconds: 90 });
    await outcome(() => api.takeCard("b1", {} as never));
    expect(limits).toEqual([105_000]);
  });
});
