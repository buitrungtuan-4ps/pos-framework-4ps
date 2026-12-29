// `state/draft-walk-in.ts` (UX-16, ADR-0204 decision 5): a draft walk-in opens its order on the edge
// at the first item. A refused open opened nothing, so the next tap opens again. An open with no
// answer may have opened one the till cannot tell apart, so the draft opens nothing more and says
// the order is not confirmed.

import { afterEach, describe, expect, it, vi } from "vitest";

import { api, ApiError } from "../src/api/client";
import { t } from "../src/i18n";
import { errorMessage } from "../src/lib/errors";
import { DRAFT, draftWalkIn, keyToAddTo, walkInHeading } from "../src/state/draft-walk-in";
import { queueNumberFor, refreshQueueNumbers } from "../src/state/queue-numbers";

const OPENED = { order_id: "01JDRAFTORDER0000000000001", business_date: "2026-11-04", queue_number: 7 };

function opens(...outcomes: (Error | null)[]) {
  const sent = vi.spyOn(api, "openOrder");
  for (const outcome of outcomes) {
    sent.mockImplementationOnce(() => (outcome === null ? Promise.resolve(OPENED) : Promise.reject(outcome)));
  }
  vi.spyOn(api, "liveOrders").mockResolvedValue([]);
  vi.spyOn(api, "kitchenOrders").mockResolvedValue([]);
  return sent;
}

async function tap(): Promise<unknown> {
  try {
    return await keyToAddTo(DRAFT, "draft", () => undefined);
  } catch (caught) {
    return caught;
  }
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("a draft walk-in's first open", () => {
  it("refused, lets the next tap open it again", async () => {
    draftWalkIn();
    const refusal = new ApiError(409, "no shift", "OPEN_SHIFT_REQUIRED");
    const sent = opens(refusal, null);
    expect(await tap()).toBe(refusal);
    const moved: string[] = [];
    await keyToAddTo(DRAFT, "draft", (path) => moved.push(path));
    expect(sent).toHaveBeenCalledTimes(2);
    expect(moved).toEqual([`/order/${OPENED.order_id}`]);
  });

  it("unanswered, opens nothing more and says the order is not confirmed", async () => {
    draftWalkIn();
    const sent = opens(new TypeError("network"), null);
    const first = await tap();
    const second = await tap();
    expect(sent).toHaveBeenCalledTimes(1);
    expect(errorMessage(first)).toBe(t("order.draft_unconfirmed"));
    expect(errorMessage(second)).toBe(t("order.draft_unconfirmed"));
  });

  it("given up by the edge's own limit (408), is unanswered and not refused", async () => {
    draftWalkIn();
    const sent = opens(new ApiError(408, "Request Timeout"), null);
    await tap();
    expect(errorMessage(await tap())).toBe(t("order.draft_unconfirmed"));
    expect(sent).toHaveBeenCalledTimes(1);
  });

  it("unanswered, opens again only on a new draft", async () => {
    draftWalkIn();
    const sent = opens(new TypeError("network"), null);
    await tap();
    draftWalkIn();
    await tap();
    expect(sent).toHaveBeenCalledTimes(2);
  });
});

// UX Phase 1, ux-store #9 and #10: a walk-in's heading read "Counter order" whatever type was
// chosen, with no number, and the kitchen called a paid counter order by its id's last characters.
describe("a walk-in's heading", () => {
  it("names the type chosen, then the number the guest is called by", async () => {
    draftWalkIn("SALES_CHANNEL_TAKEAWAY", { order_type: "ORDER_TYPE_TAKEAWAY" });
    expect(walkInHeading(DRAFT)).toBe("Take away");
    opens(null);
    await tap();
    expect(walkInHeading(OPENED.order_id)).toBe("Take away · No. 7");
  });
});

describe("the kitchen's number for a counter order", () => {
  it("is read from today's settled bills once the order has left the open list", async () => {
    vi.spyOn(api, "openOrders").mockResolvedValue([]);
    vi.spyOn(api, "settledBills").mockResolvedValue([
      { order_id: "01JPAIDCOUNTER000000000008", queue_number: 8 } as never,
    ]);
    await refreshQueueNumbers(["01JPAIDCOUNTER000000000008"]);
    expect(queueNumberFor("01JPAIDCOUNTER000000000008")).toBe(8);
  });
});
