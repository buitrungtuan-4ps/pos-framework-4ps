// The pay screen's arithmetic and wording that need no screen (`../screens/Pay.tsx`): what a reduced
// bill is, what a void gave back, which tip keys are worth offering, a guest's share of an even
// split, a split by seat, and what the settled panel says about the receipt. Moved out of the
// screen unchanged, so each can be tested on its own (`unit/pay-figures.test.ts`).

import type { CheckResponse, VoidBillResponse } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import { roundToIncrement } from "../lib/money";
import { printOutcomeKey } from "../lib/print";
import { formatAmount } from "./store";

// The action waiving a fee cites (ADR-0159 decision 5), its own again: a reason for forgiving a
// service charge is not necessarily one for taking money off the food.
export const WAIVE_FEE = "REASON_ACTION_WAIVE_FEE";

// Whether the bill was reduced — a discount or a comp — when the screen spells out its arithmetic.
export function reduced(totals: CheckResponse): boolean {
  return totals.discount_total.amount_minor > 0 || totals.comp_total.amount_minor > 0;
}

// What voiding a part-paid bill gave back, as the voided panel says it: the cash from the drawer
// and what other tenders reverse. Null where the void gave nothing back, as an unpaid bill's does.
export function givenBackLine(voided: VoidBillResponse): string | null {
  const cash = voided.cash_returned;
  const other = voided.other_reversed;
  if ((cash?.amount_minor ?? 0) === 0 && (other?.amount_minor ?? 0) === 0) {
    return null;
  }
  const none = { currency_code: cash?.currency_code ?? other?.currency_code ?? "", amount_minor: 0 };
  return t("pay.void_gave_back", { cash: formatAmount(cash ?? none), other: formatAmount(other ?? none) });
}

// Whether a set of tip keys is still worth offering: every key positive, and no two the same.
//
// The guard on the cash snap below. On a bill of 8,000₫ a 1,000₫ increment turns 5/10/15% into 0,
// 1,000 and 1,000 — a dead button and a duplicate, on a row whose buttons carry an amount and
// nothing else, so a cashier cannot tell which is which or why one of them does nothing. The exact
// figures are less tidy and strictly more useful, so the snap stands down rather than degrading the
// row it was meant to improve. Asked of the keys in the store's order, which need not be ascending
// (ADR-0160), so it compares each key with every other rather than with the one before it.
//
// The counter's pay pad (`Takeaway.tsx`) keeps a copy of this guard and of the pay screen's
// `tipKeys`, in step by hand until a third screen needs them (`docs/design-principles.md`, rule of
// three).
export function distinctAndSpendable(keys: readonly number[]): boolean {
  return keys.every((amount, index) => amount > 0 && keys.indexOf(amount) === index);
}

// The tip keys the row offers, given each key's exact whole-minor-unit share of the bill and the
// store's cash rounding increment, null where its country does not round cash. Snapped to the
// increment where there is one, unless the snap would leave a dead or a duplicate key; then the
// exact shares stand. The pay screen's `tipKeys` says why.
export function spendableTipKeys(exact: number[], increment: number | null): number[] {
  if (increment === null) {
    return exact;
  }
  const snapped = exact.map((amount) => roundToIncrement(amount, increment));
  return distinctAndSpendable(snapped) ? snapped : exact;
}

// The next guest's share of an even split: what is left divided by the shares still to pay
// (`left`), rounded up, and the last share is whatever remains, so the shares add up to the total
// exactly (the edge refuses anything else) and none is more than one minor unit off another.
// Counted with a remainder, not a division rounded up (ADR-0028).
export function shareOf(rest: number, left: number): number {
  if (left <= 1) {
    return rest;
  }
  const whole = (rest - (rest % left)) / left;
  return rest % left === 0 ? whole : whole + 1;
}

// The bill's lines by the seat each was ordered for, seats in order and the table's own lines last:
// the partition a split by seat proposes (ADR-0128). Null when it would not split anything —
// everything on one seat. A line `seatOf` does not know goes with the table's, so the parts still
// cover exactly what the bill does, which is the one shape the edge accepts.
export function seatPartition(
  ids: readonly string[],
  seatOf: ReadonlyMap<string, number | undefined>,
): string[][] | null {
  const bySeat = new Map<number, string[]>();
  const tables: string[] = [];
  for (const lineId of ids) {
    const seat = seatOf.get(lineId);
    if (seat === undefined) {
      tables.push(lineId);
    } else {
      bySeat.set(seat, [...(bySeat.get(seat) ?? []), lineId]);
    }
  }
  const parts = [...bySeat.entries()].sort(([a], [b]) => a - b).map(([, lines]) => lines);
  if (tables.length > 0) {
    parts.push(tables);
  }
  return parts.length > 1 ? parts : null;
}

/**
 * What the till says about the receipt (ADR-0100). An edge built before C2 sends no
 * `receipt_print`, so the old "Printing receipt…" wording is the fallback — the one case where the
 * till genuinely does not know whether paper came out.
 */
export function receiptPrintKey(outcome: string | undefined): MessageKey {
  return outcome === undefined
    ? "pay.printing"
    : printOutcomeKey(outcome, "pay.printed", "pay.print_unavailable");
}
