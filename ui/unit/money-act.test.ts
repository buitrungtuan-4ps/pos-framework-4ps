// `state/money-act.ts` (ADR-0196, ADR-0204): a money act refused before sending paints nothing, a
// refusal rolls back with its sentence, and an act with no answer stays pending and the same request is
// sent again under its key — fast, then slow and "unreachable" — until the edge answers it.

import { createRoot } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ApiError, api } from "../src/api/client";
import { isRefusal, isUnconfirmed, type MoneyActName, type Recheck, useMoneyAct } from "../src/state/money-act";
import { locked, lockTill, signedInAs } from "../src/state/session";

/** A clock and timers the test moves by hand. */
function fakeTime() {
  let clock = 0;
  let queue: { at: number; run: () => void; id: number }[] = [];
  let next = 1;
  return {
    now: () => clock,
    timers: {
      set: (run: () => void, ms: number) => {
        queue.push({ at: clock + ms, run, id: next });
        return next++;
      },
      clear: (id: number) => {
        queue = queue.filter((entry) => entry.id !== id);
      },
    },
    async advance(ms: number) {
      clock += ms;
      const due = queue.filter((entry) => entry.at <= clock);
      queue = queue.filter((entry) => entry.at > clock);
      for (const entry of due) entry.run();
      await new Promise((settled) => setTimeout(settled, 0));
    },
  };
}

function setup(recheck: (subject: string, sent: string) => Promise<Recheck<string>>, kind: MoneyActName = "settle") {
  const time = fakeTime();
  const committed: string[] = [];
  const { act, leave } = createRoot((leave) => {
    const act = useMoneyAct<string, string | undefined>({
      act: kind,
      recheck: (subject, sent) => recheck(subject, sent ?? ""),
      committed: (value, sent) => committed.push(sent === undefined ? value : `${value} for ${sent}`),
      timers: time.timers,
      now: time.now,
    });
    return { act, leave };
  });
  return { act, committed, time, leave };
}

/** The next of `answers`: a value, or an error thrown. */
function give(answers: (string | Error)[]): string {
  const next = answers.shift();
  if (typeof next === "string") return next;
  throw next ?? new Error("no more answers");
}

describe("an answer from the edge", () => {
  it("is a refusal, unless the act may still be running or have been done", () => {
    expect(isRefusal(new ApiError(409, "the bill is not open", "BILL_NOT_OPEN"))).toBe(true);
    expect(isRefusal(new ApiError(503, "try again", "STORE_BUSY"))).toBe(true);
    expect(isRefusal(new ApiError(408, "", null))).toBe(false);
    expect(isRefusal(new ApiError(429, "", null))).toBe(false);
    expect(isRefusal(new ApiError(503, "unavailable", "STORE_UNAVAILABLE"))).toBe(false);
    expect(isRefusal(new TypeError("Failed to fetch"))).toBe(false);
  });
});

describe("a money act", () => {
  it("that outlasts the edge's request limit stays pending and is sent again", async () => {
    const { act, committed, time } = setup(async () => null);
    const answers = [new ApiError(408, "", null), new ApiError(409, "", "REQUEST_IN_PROGRESS"), "paid"];
    await act.run("bill-408", () => null, async () => give(answers));
    expect(act.refusal()).toBeNull();
    expect(act.phase()).toBe("checking");
    await time.advance(2_000);
    expect(committed).toEqual([]);
    await time.advance(2_000);
    expect(committed).toEqual(["paid"]);
  });

  it("refused before sending sends nothing and paints nothing", async () => {
    const { act } = setup(async () => null);
    let sent = 0;
    await act.run("bill-1", () => "No.", async () => {
      sent += 1;
      return "x";
    });
    expect(sent).toBe(0);
    expect(act.phase()).toBe("idle");
    expect(act.refusal()).toBe("No.");
    // Blocked until dismissed.
    await act.run("bill-1", () => null, async () => "x");
    expect(sent).toBe(0);
    act.dismiss();
    expect(act.refusal()).toBeNull();
  });

  it("refused by the edge rolls back with the edge's sentence", async () => {
    const { act, committed } = setup(async () => null);
    await act.run("bill-2", () => null, async () => {
      throw new ApiError(409, "the bill is not open", null);
    });
    expect(act.phase()).toBe("idle");
    expect(act.refusal()).toBe("the bill is not open");
    expect(committed).toEqual([]);
    expect(isUnconfirmed("bill-2")).toBe(false);
  });

  it("with no answer stays pending, is sent again, and takes the edge's answer", async () => {
    let answer: string | Error = new TypeError("network");
    let sends = 0;
    const { act, committed, time } = setup(async () => null);
    await act.run("bill-3", () => null, async () => {
      sends += 1;
      return give([answer]);
    });
    expect(act.phase()).toBe("checking");
    expect(isUnconfirmed("bill-3")).toBe(true);
    // Never offered again while unconfirmed.
    let offered = 0;
    await act.run("bill-3", () => null, async () => {
      offered += 1;
      return "y";
    });
    expect(offered).toBe(0);

    await time.advance(2_000);
    expect(sends).toBe(2);
    expect(act.phase()).toBe("checking");
    for (let elapsed = 2_000; elapsed < 32_000; elapsed += 2_000) await time.advance(2_000);
    expect(act.phase()).toBe("unreachable");
    const fast = sends;
    await time.advance(2_000);
    expect(sends).toBe(fast);
    answer = "receipt 42";
    await time.advance(10_000);
    expect(committed).toEqual(["receipt 42"]);
    expect(act.phase()).toBe("idle");
    expect(isUnconfirmed("bill-3")).toBe(false);
  });

  it("sent again rolls back with the sentence the edge then refuses it with", async () => {
    const { act, committed, time } = setup(async () => null);
    const answers = [new ApiError(503, "unavailable", "STORE_UNAVAILABLE"), new ApiError(409, "Not open.", null)];
    await act.run("bill-4", () => null, async () => give(answers));
    expect(act.phase()).toBe("checking");
    await time.advance(2_000);
    expect(act.phase()).toBe("idle");
    expect(act.refusal()).toBe("Not open.");
    expect(committed).toEqual([]);
  });

  it.each([
    new ApiError(409, "", "REQUEST_DONE_ANSWER_NOT_KEPT"),
    new ApiError(422, "", "IDEMPOTENCY_KEY_REUSED"),
  ])("whose answer the edge cannot give again is read from its subject: %s", async (again) => {
    const { act, committed, time } = setup(async (subject) => ({ committed: `read ${subject}` }));
    const answers = [new TypeError("network"), again];
    await act.run("bill-6", () => null, async () => give(answers));
    await time.advance(2_000);
    expect(committed).toEqual(["read bill-6"]);
  });
});

describe("a sign-in that lapsed while an act was out", () => {
  it("is waited for, and the act then has the edge's own answer", async () => {
    const recheck = vi.fn(async () => ({ refused: "judged with nobody signed in" }));
    const { act, committed, time } = setup(recheck);
    const answers = [new TypeError("network"), new ApiError(403, "sign in to act on this device", null), "paid"];
    await act.run("bill-lapsed", () => null, async () => give(answers));
    await time.advance(2_000);
    expect(recheck).not.toHaveBeenCalled();
    expect(act.phase()).toBe("checking");
    await time.advance(2_000);
    expect(committed).toEqual(["paid"]);
  });

  it("holds the sends while the till is locked", async () => {
    const { act, committed, time } = setup(async () => null);
    let sends = 0;
    await act.run("bill-locked", () => null, async () => {
      sends += 1;
      return give(sends === 1 ? [new TypeError("network")] : ["paid"]);
    });
    lockTill();
    expect(locked()).toBe(true);
    await time.advance(2_000);
    await time.advance(40_000);
    expect(sends).toBe(1);
    signedInAs("S01", "employee-1");
    expect(locked()).toBe(false);
    await time.advance(2_000);
    expect(committed).toEqual(["paid"]);
  });
});

describe("the key of an act", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("is one for every send of it, and another for the next act", async () => {
    const sent: string[] = [];
    let lost = true;
    vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
      const key = new Headers(init.headers).get("idempotency-key");
      sent.push(`${init.method} ${new URL(url, "http://till").pathname.split("/").pop()} ${key}`);
      if (lost && url.endsWith("/comp")) throw new TypeError("network");
      return new Response("{}");
    });
    const { act, time } = setup(async () => null);
    const both = () =>
      act.run("bill-7", () => null, async (keyed) => {
        await keyed(() => api.settleBill("bill-7", { payments: [] }));
        await api.billCheck("bill-7");
        await keyed(() => api.compLine("bill-7", { order_line_id: "a", reason_code_id: "b" }));
        return "done";
      });
    await both();
    lost = false;
    await time.advance(2_000);
    await vi.waitFor(() => expect(act.phase()).toBe("idle"));
    const first = sent.splice(0);
    expect(first).toHaveLength(6);
    expect(first.slice(3)).toEqual(first.slice(0, 3));
    const keys = first.slice(0, 3).map((line) => line.split(" ")[2] ?? "");
    expect(keys[0]).toMatch(/^[0-9a-f]{32}-1$/);
    expect(keys[1]).toBe("null");
    expect(keys[2]).toBe(keys[0]?.replace("-1", "-2"));

    await both();
    expect(sent).not.toContain(first[0]);
  });
});

describe("a money act left unconfirmed", () => {
  it("is picked up again only by the act that left it, and sent under its first key", async () => {
    const split = setup(async () => null, "split");
    await split.act.run("bill-5", () => null, async () => give(answers));
    // A screen opened again: the settle there does not take the split's subject as its own.
    const settle = setup(async () => ({ committed: "settled" }), "settle");
    settle.act.resume("bill-5");
    expect(settle.act.phase()).toBe("idle");
    const again = setup(async () => null, "split");
    again.act.resume("bill-5");
    expect(again.act.phase()).toBe("checking");
    await again.time.advance(2_000);
    expect(again.committed).toEqual(["split"]);
    expect(isUnconfirmed("bill-5")).toBe(false);
  });
  const answers: (string | Error)[] = [new TypeError("network"), "split"];

  it("is settled with what the screen that left it had sent", async () => {
    const first = setup(async () => null, "take");
    const answers = [new TypeError("network"), new ApiError(409, "", "REQUEST_DONE_ANSWER_NOT_KEPT")];
    await first.act.run("bill-8", () => null, async () => give(answers), "share 2");
    first.leave();
    const second = setup(async (_subject, sent) => ({ committed: `read with ${sent}` }), "take");
    second.act.resume("bill-8");
    expect(second.act.sent()).toBe("share 2");
    await second.time.advance(2_000);
    expect(second.committed).toEqual(["read with share 2 for share 2"]);
    // The screen that closed asks no more.
    await first.time.advance(60_000);
    expect(first.committed).toEqual([]);
  });

  it("is picked up by a screen opened while its first send is still out", async () => {
    const first = setup(async () => null, "take");
    let lose = (_caught: Error) => {};
    let sends = 0;
    const running = first.act.run("bill-9", () => null, () => {
      sends += 1;
      return sends === 1 ? new Promise<string>((_, reject) => (lose = reject)) : Promise.resolve("taken");
    });
    first.leave();
    const second = setup(async () => null, "take");
    second.act.resume("bill-9");
    expect(second.act.phase()).toBe("checking");
    lose(new TypeError("network"));
    await running;
    await second.time.advance(2_000);
    expect(second.committed).toEqual(["taken"]);
    expect(isUnconfirmed("bill-9")).toBe(false);
  });

  it("says what another act on its subject waits for, and lets it through once answered", async () => {
    const discount = setup(async () => null, "discount");
    const answers = [new TypeError("network"), new TypeError("network"), "taken off"];
    await discount.act.run("bill-10", () => null, async () => give(answers));
    discount.leave();
    const settle = setup(async () => null, "settle");
    const pay = () => settle.act.run("bill-10", () => null, async () => "paid");
    await pay();
    expect(settle.act.refusal()).toContain("the discount");
    settle.act.dismiss();
    await vi.waitFor(() => expect(answers).toHaveLength(1));
    expect(isUnconfirmed("bill-10")).toBe(true);
    await pay();
    await vi.waitFor(() => expect(isUnconfirmed("bill-10")).toBe(false));
    settle.act.dismiss();
    await pay();
    expect(settle.committed).toEqual(["paid"]);
  });
});

describe("a flow's refusal (ADR-0192)", () => {
  it("names the step the edge says comes first, in words rather than its id (ADR-0254)", async () => {
    const { errorMessage } = await import("../src/lib/errors");
    const message = errorMessage(
      new ApiError(409, "step guests of flow dine_in comes first", "FLOW_PREREQUISITE_UNMET"),
    );
    expect(message).toContain("(the guest count)");
    expect(message).not.toContain("guests");
  });
});
