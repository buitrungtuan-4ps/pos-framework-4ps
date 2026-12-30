// Cash in and out of the drawer outside a sale as money acts (ADR-0165, ADR-0186, ADR-0196,
// ADR-0204): a paid in, a paid out and a drop to the safe, and the drawer opened without a sale.
//
// A movement is refused at once where the till can tell, pending until the edge answers, and, with
// no answer, checked by reading the drawer's shift again: made once the shift's total for that way
// has grown by the amount since a read taken just before the request. The shift then shows the
// edge's totals; what the drawer did is not known from a read, so it is not said.
//
// The drawer opened without a sale changes nothing a read can show, so where the edge no longer has its
// answer the till says it is unconfirmed, and the cashier, who can see the drawer, dismisses it
// (ADR-0204 decision 5).

import { api } from "../api/client";
import type { ApproverRequest, CountBreakdown, DrawerOutcome, ShiftResponse } from "../api/schemas";
import { t } from "../i18n";
import { reasonMessage } from "../lib/errors";
import { PRECHECKED } from "../package/prechecks";
import { type Keyed, type MoneyPhase, type Recheck, useMoneyAct } from "./money-act";
import { recordSafeDrop } from "./safe-drop";
import { addsUp } from "./shift-acts";
import { applyShift, openDrawerNoSale, recordCashMovement, state } from "./store";

export type MovementKind = "paid_in" | "paid_out" | "safe_drop";

const ACTION = { paid_in: "cash.movement.paid_in", paid_out: "cash.movement.paid_out", safe_drop: "cash.movement.safe_drop" } as const;

/** The shift's running total a movement of `kind` adds to, as the edge reports it. */
function totalOf(shift: ShiftResponse, kind: MovementKind): number {
  const figure = { paid_in: shift.paid_in_amount, paid_out: shift.paid_out_amount, safe_drop: shift.dropped_amount }[kind];
  return figure?.amount_minor ?? 0;
}

/** What the till can tell about a movement before sending it: no open shift, or notes that do not add up. */
export function movementRefusal(kind: MovementKind, minor: number, breakdown?: CountBreakdown): string | null {
  const checked = PRECHECKED[ACTION[kind]] ?? [];
  if (checked.includes("SHIFT_NOT_OPEN") && state.shift?.state !== "SHIFT_STATE_OPEN") {
    return reasonMessage("SHIFT_NOT_OPEN");
  }
  return checked.includes("COUNT_DOES_NOT_ADD_UP") && !addsUp(minor, breakdown)
    ? reasonMessage("COUNT_DOES_NOT_ADD_UP")
    : null;
}

/** A movement as sent: which way, how much, and the shift's total for that way just before. */
interface Sent {
  readonly kind: MovementKind;
  readonly minor: number;
  before: number | null;
}

/** What a committed movement came to: the edge's answer, or a re-read with no word of the drawer. */
export interface Moved {
  readonly kind: MovementKind;
  readonly minor: number;
  readonly drawer: DrawerOutcome | null;
}

/** What the edge says now about a movement with no answer. */
export async function recheckMovement(shiftId: string, sent: Sent): Promise<Recheck<Moved>> {
  const current = await api.currentShift();
  if (current?.shift_id !== shiftId) {
    return { refused: t("shift.movement_ended") };
  }
  if (sent.before !== null && totalOf(current, sent.kind) - sent.before >= sent.minor) {
    applyShift(current);
    return { committed: { kind: sent.kind, minor: sent.minor, drawer: null } };
  }
  return { refused: t("shift.movement_not_made") };
}

/** The Shift screen's paid in, paid out and drop to the safe, one at a time. */
export function useMovementAct(onMoved: (moved: Moved) => void) {
  const act = useMoneyAct<Moved, Sent>({
    act: "movement",
    on: () => state.shift?.shiftId,
    recheck: recheckMovement,
    committed: onMoved,
  });
  const send = async (shiftId: string, sent: Sent, request: () => Promise<DrawerOutcome | undefined>, keyed: Keyed): Promise<Moved> => {
    if (sent.before === null) {
      const current = await api.currentShift();
      sent.before = current?.shift_id === shiftId ? totalOf(current, sent.kind) : null;
    }
    return { kind: sent.kind, minor: sent.minor, drawer: (await keyed(request)) ?? null };
  };
  const begin = (shiftId: string, kind: MovementKind, minor: number, request: () => Promise<DrawerOutcome | undefined>, breakdown?: CountBreakdown) => {
    const sent: Sent = { kind, minor, before: null };
    void act.run(shiftId, () => movementRefusal(kind, minor, breakdown), (keyed) => send(shiftId, sent, request, keyed), sent);
  };
  return {
    ...act,
    pending: (): { act: MovementKind; phase: MoneyPhase } | null =>
      act.phase() === "idle" ? null : { act: act.sent()?.kind ?? "paid_in", phase: act.phase() },
    /** A paid in or out of `minor`, for `reasonCodeId`. */
    move: (shiftId: string, way: "in" | "out", minor: number, reasonCodeId: string) =>
      begin(shiftId, way === "in" ? "paid_in" : "paid_out", minor, () => recordCashMovement(shiftId, way, minor, reasonCodeId)),
    /** A drop of `minor` to the safe, counted note by note where `breakdown` says so. */
    drop: (shiftId: string, minor: number, breakdown?: CountBreakdown, reasonCodeId?: string) =>
      begin(shiftId, "safe_drop", minor, () => recordSafeDrop(shiftId, minor, breakdown, reasonCodeId), breakdown),
  };
}

/** The drawer opened without a sale. `resumed` is told when one left unanswered is picked up. */
export function useNoSaleAct(onOpened: (outcome: DrawerOutcome) => void, resumed: () => void) {
  const act = useMoneyAct<DrawerOutcome>({
    act: "no_sale",
    on: () => "no_sale",
    resumed,
    recheck: async () => ({ refused: t("shift.no_sale_unconfirmed") }),
    committed: onOpened,
  });
  return {
    sending: () => act.phase() !== "idle",
    refusal: act.refusal,
    dismiss: act.dismiss,
    open: (reasonCodeId: string, approval: ApproverRequest | undefined) =>
      act.run("no_sale", () => null, () => openDrawerNoSale(reasonCodeId, approval)),
  };
}
