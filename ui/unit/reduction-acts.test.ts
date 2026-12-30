// `state/reduction-acts.ts`: what the till refuses about a discount or a waive before sending it, and
// a waive with no answer, picked up by the next screen on its bill.

import { createRoot } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ApiError, api } from "../src/api/client";
import type { BillCheckResponse } from "../src/api/schemas";
import { isUnconfirmed } from "../src/state/money-act";
import { discountRefusal, useWaiveAct, waiveRefusal } from "../src/state/reduction-acts";

const MANAGER = { approver_code: "M01", approver_pin: "5678" };

describe("a discount, before it is sent", () => {
  it("is refused when larger than the bill", () => {
    expect(discountRefusal({ amount: 200, due: 100, needsApprover: false, approval: undefined })).not.toBeNull();
  });
  it("is refused when the store asks a manager and none was typed", () => {
    expect(discountRefusal({ amount: 50, due: 100, needsApprover: true, approval: undefined })).not.toBeNull();
  });
  it("goes when it fits the bill and any manager asked for is typed", () => {
    expect(discountRefusal({ amount: 50, due: 100, needsApprover: true, approval: MANAGER })).toBeNull();
    expect(discountRefusal({ amount: 50, due: null, needsApprover: false, approval: undefined })).toBeNull();
  });
});

describe("a waive, before it is sent", () => {
  it("is refused for a fee its rule does not let staff waive", () => {
    expect(waiveRefusal({ waivable: false, asks: false, approval: undefined })).not.toBeNull();
  });
  it("is refused without the manager the store asks for, and goes with one", () => {
    expect(waiveRefusal({ waivable: true, asks: true, approval: undefined })).not.toBeNull();
    expect(waiveRefusal({ waivable: true, asks: true, approval: MANAGER })).toBeNull();
  });
});

describe("a waive the edge did not answer", () => {
  afterEach(() => void vi.useRealTimers());

  const bill = (fees: readonly string[]) =>
    ({ state: "BILL_STATE_OPEN", fee_lines: fees.map((fee_id) => ({ fee_id })) }) as unknown as BillCheckResponse;
  /**
   * Sends a waive of `fee-1` whose answer is lost, leaves the screen, and opens another on the bill,
   * which sends the same request again; the edge did it once and no longer has the answer.
   */
  async function leftAndOpenedAgain(billId: string, fees: readonly string[]) {
    vi.useFakeTimers();
    vi.spyOn(api, "waiveFee").mockRejectedValueOnce(new TypeError("Failed to fetch")).mockRejectedValue(new ApiError(409, "", "REQUEST_DONE_ANSWER_NOT_KEPT"));
    vi.spyOn(api, "billCheck").mockResolvedValue(bill(fees));
    const screen = () => {
      const waived = vi.fn();
      return createRoot((dispose) => ({ act: useWaiveAct(() => null, waived), waived, dispose }));
    };
    const first = screen();
    first.act.send(billId, "fee-1", "reason-1", undefined, () => null);
    await vi.advanceTimersByTimeAsync(0);
    expect(first.act.phase()).toBe("checking");
    first.dispose();
    const second = screen();
    second.act.resume(billId);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(isUnconfirmed(billId)).toBe(false);
    return second;
  }

  it("is waived when the fee has left the bill", async () => {
    const { act, waived } = await leftAndOpenedAgain("bill-waived", ["fee-2"]);
    expect(waived).toHaveBeenCalledTimes(1);
    expect(act.refusal()).toBeNull();
  });

  it("was not made when the fee is still on it", async () => {
    const { act, waived } = await leftAndOpenedAgain("bill-kept", ["fee-1", "fee-2"]);
    expect(waived).not.toHaveBeenCalled();
    expect(act.refusal()).not.toBeNull();
  });
});
