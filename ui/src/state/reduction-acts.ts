// Taking money off a bill as money acts (ADR-0196, ADR-0204): a discount and a fee's waive. Each is
// refused at once where the till can tell, pending until the edge answers, and, with no answer,
// checked by reading the bill again: a discount by whether the bill's discount grew past what it
// was just before the request, a waive by whether the fee has left the bill.

import type { Accessor } from "solid-js";

import { type ApiError, api } from "../api/client";
import type { ApproverRequest, CheckResponse } from "../api/schemas";
import { t } from "../i18n";
import { reasonMessage } from "../lib/errors";
import { PRECHECKED, WRITES_PENDING } from "../package/prechecks";
import { type MoneyAct, type Recheck, useMoneyAct } from "./money-act";
import { writesPending } from "./edge-write";
import { applyDiscount, type DiscountAsk, waiveFee } from "./store";

/** The first of an act's checks that refuses, as the operator's sentence, or null. */
function firstRefusal(checks: readonly (readonly [string, boolean])[], checked: readonly string[]): string | null {
  for (const [token, refused] of checks) {
    if (refused && checked.includes(token)) {
      return token === WRITES_PENDING ? t("pay.wait_for_writes") : reasonMessage(token);
    }
  }
  return null;
}

/** What the till can tell about a discount before sending it. */
export function discountRefusal(options: {
  /** The amount, or null for a rate, whose amount only the edge works out. */
  readonly amount: number | null;
  readonly due: number | null;
  readonly needsApprover: boolean;
  readonly approval: ApproverRequest | undefined;
}): string | null {
  return firstRefusal(
    [
      [WRITES_PENDING, writesPending()],
      ["APPROVAL_REQUIRED", options.needsApprover && options.approval === undefined],
      ["REDUCTION_EXCEEDS_BILL", options.due !== null && options.amount !== null && options.amount > options.due],
    ],
    PRECHECKED["billing.bill.discount"] ?? [],
  );
}

/** What the till can tell about a waive before sending it. */
export function waiveRefusal(options: {
  readonly waivable: boolean;
  readonly asks: boolean;
  readonly approval: ApproverRequest | undefined;
}): string | null {
  return firstRefusal(
    [
      [WRITES_PENDING, writesPending()],
      ["APPROVAL_REQUIRED", options.asks && options.approval === undefined],
      ["FEE_NOT_WAIVABLE", !options.waivable],
    ],
    PRECHECKED["billing.fee.waive"] ?? [],
  );
}

/**
 * The bill's discount or comp just before the request; null when that read never came back, which means
 * the request was never sent.
 */
export interface Before {
  before: number | null;
}

export interface DiscountAct extends MoneyAct<CheckResponse, Before> {
  readonly send: (
    billId: string,
    ask: DiscountAsk,
    reasonCodeId: string,
    approval: ApproverRequest | undefined,
    precheck: () => string | null,
  ) => void;
}

/**
 * A screen's discount as a money act; `onApplied` takes the bill as the edge re-priced it. `resumed` is
 * told when one left on the bill on screen is picked up.
 */
export function useDiscountAct(options: {
  readonly on: Accessor<string | null>;
  readonly resumed: () => void;
  readonly onApplied: (totals: CheckResponse) => void;
  readonly refusalMessage?: (caught: ApiError) => string;
}): DiscountAct {
  const recheck = async (billId: string, { before }: Before): Promise<Recheck<CheckResponse>> => {
    const bill = await api.billCheck(billId);
    if (bill.state !== "BILL_STATE_OPEN") {
      return { refused: t("pay.ended_unconfirmed") };
    }
    return before !== null && bill.discount_total.amount_minor > before
      ? { committed: bill }
      : { refused: t("pay.discount_not_made") };
  };
  const act = useMoneyAct<CheckResponse, Before>({ act: "discount", recheck, committed: options.onApplied, ...options });
  const send: DiscountAct["send"] = (billId, ask, reasonCodeId, approval, precheck) => {
    const sent: Before = { before: null };
    void act.run(billId, precheck, async (keyed) => {
      sent.before ??= (await api.billCheck(billId)).discount_total.amount_minor;
      return keyed(() => applyDiscount(billId, ask, reasonCodeId, approval));
    }, sent);
  };
  return { ...act, send };
}

/** A waive's `sent` is the fee's id. */
export interface WaiveAct extends MoneyAct<CheckResponse, string> {
  readonly send: (
    billId: string,
    feeId: string,
    reasonCodeId: string,
    approval: ApproverRequest | undefined,
    precheck: () => string | null,
  ) => void;
}

/** A screen's fee waive as a money act; `onWaived` takes the bill as the edge now has it. */
export function useWaiveAct(billOnScreen: Accessor<string | null>, onWaived: (totals: CheckResponse) => void): WaiveAct {
  const recheck = async (billId: string, feeId: string): Promise<Recheck<CheckResponse>> => {
    const bill = await api.billCheck(billId);
    if (bill.state !== "BILL_STATE_OPEN") {
      return { refused: t("pay.ended_unconfirmed") };
    }
    return bill.fee_lines.some((line) => line.fee_id === feeId)
      ? { refused: t("pay.waive_not_made") }
      : { committed: bill };
  };
  const act = useMoneyAct<CheckResponse, string>({ act: "waive", on: billOnScreen, recheck, committed: onWaived });
  const send: WaiveAct["send"] = (billId, fee, reasonCodeId, approval, precheck) => {
    void act.run(billId, precheck, () => waiveFee(billId, fee, reasonCodeId, approval), fee);
  };
  return { ...act, send };
}
