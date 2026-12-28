// Bills: the open bills on a table, what it owes, and the acts on a bill (discount, waiver, reprice,
// void, split, merge, settle) with the store updated from the edge's answer.

import { produce } from "solid-js/store";
import { api } from "../../api/client";
import { ownOverride } from "../drawer-access";
import { afterLastVoid, closeBill } from "../closing";
import type { ApproverRequest, BillResponse } from "../../api/schemas";
import type { Money, Ratio } from "../../lib/money";
import type { BillCheckResponse, BuyerRequest, CheckResponse } from "../../api/schemas";
import type { DiscountResponse } from "../../api/schemas";
import type { PaymentRequest } from "../../api/schemas";
import type { VoidBillResponse } from "../../api/schemas";
import { setState, state } from "./core";
import { walkInOrder } from "./counter";

// The bill the pay screen settles next on this table: the oldest one still open, so a split table's
// parts are offered in the order they were split off.
export function openBillFor(tableId: string): string | undefined {
  return state.openBills[tableId]?.[0];
}

// Every bill still open on this table, oldest first.
export function openBillsFor(tableId: string): readonly string[] {
  return state.openBills[tableId] ?? [];
}

// The bill total the operator collects, computed client-side from the captured line totals and the
// bootstrap's single 10% standard rate — the same arithmetic the edge does for one tax class. Tax
// What the table owes right now, asked of the edge (roadmap-v3 E5). The till used to add the lines up
// itself and apply a tax rate hardcoded at 10%, so a store on any other rate — or with more than one
// tax class — showed the guest one number and settled against another. The edge assembles this with
// the same `billing::assemble` the settle path runs, so there is one calculation, in the domain.
export async function loadCheck(tableId: string): Promise<CheckResponse> {
  const walkIn = walkInOrder(tableId);
  return walkIn === undefined ? api.check(tableId) : api.checkOrder(walkIn);
}

export function openBillCount(): number {
  return Object.values(state.openBills).reduce((count, ids) => count + ids.length, 0);
}

// Voids a bill before it settles. A bill is money whether or not the kitchen started, so it needs a
// manager — unless the store enforces each person's own set and the person holds the void directly,
// which is why `approval` is optional (ADR-0158).
//
// The table goes back to occupied. The bill is gone but the order is not — the lines are still
// there, and a cashier who voided the wrong bill can open another one on the same table.
/// Takes money off a bill, and hands back what it now comes to.
///
/// The edge's own figures are returned rather than a bare acknowledgement, and the caller shows
/// them: the till must never subtract a discount from a total itself, because the tax follows the
/// reduced base and a second opinion about it is a second price for the same meal.
///
/// The approval is optional in the shape and required by the act today. No store publishes a
/// discount ceiling, so the edge reads it as zero and every discount needs a manager — but the till
/// sends the same request either way, and the edge answers when the manager is what is missing.
export async function applyDiscount(
  billId: string,
  ask: DiscountAsk,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<DiscountResponse> {
  return api.discountBill(billId, {
    ...ask,
    reason_code_id: reasonCodeId,
    ...approval,
  });
}

// How a discount was entered (ADR-0314): an amount, or a rate of what is left on the bill, which
// the edge turns into an amount by the store's rounding. The till never computes the figure.
export type DiscountAsk = { amount: Money } | { rate: Ratio };

// Waives one of a bill's fees, citing a reason (ADR-0159 decision 5). The answer is the bill as it
// now stands, which the screen shows in place of what it held.
export async function waiveFee(
  billId: string,
  feeId: string,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<CheckResponse> {
  return api.waiveFee(billId, feeId, { reason_code_id: reasonCodeId, ...approval });
}

// A line's price the edge changed (ADR-0219): its new total, before the fan-out says so too.
export function applyRepriced(orderLineId: string, lineTotal: Money): void {
  if (state.lines[orderLineId] !== undefined) {
    setState("lines", orderLineId, { pending: false, lineTotal });
  }
}

export async function voidBill(
  billId: string,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<VoidBillResponse> {
  const voided = await api.voidBill(billId, { reason_code_id: reasonCodeId, ...approval });
  applyVoided(billId);
  return voided;
}

// A void the edge committed, whether it answered or a re-read found it later (ADR-0204).
export function applyVoided(billId: string): void {
  setState(
    produce((draft) => {
      const closed = closeBill(draft, billId);
      if (closed !== null && closed.stillOpen === 0) {
        afterLastVoid(draft, closed.table, draft.billOrder[billId]);
      }
    }),
  );
}

// What one bill owes and the lines it covers — the pay screen's figure once a table can hold more
// than one bill (ADR-0128).
export async function loadBillCheck(billId: string): Promise<BillCheckResponse> {
  return api.billCheck(billId);
}

// A split the edge committed (ADR-0128), whether it answered or a re-read of the table's bills found
// it later (ADR-0204): the parts take the source's place on its table's list, so the first part is
// the bill the pay screen offers next.
//
// The fan-out brings the same facts — each part's `billing.bill.opened`, then the split — and may
// land before this does. Either order ends with the same list: a part already folded is not added
// twice, and a source already folded away is simply not there to replace.
export function applySplit(billId: string, partIds: readonly string[]): void {
  setState(
    produce((draft) => {
      const order = draft.billOrder[billId];
      if (order !== undefined) {
        for (const id of partIds) {
          draft.billOrder[id] = order;
        }
      }
      const table = Object.keys(draft.openBills).find((key) => {
        const ids = draft.openBills[key] ?? [];
        return ids.includes(billId) || partIds.some((id) => ids.includes(id));
      });
      if (table === undefined) {
        return;
      }
      const open = draft.openBills[table] ?? [];
      const others = open.filter((id) => id !== billId && !partIds.includes(id));
      const at = open.indexOf(billId);
      draft.openBills[table] =
        at < 0 ? [...partIds, ...others] : [...others.slice(0, at), ...partIds, ...others.slice(at)];
    }),
  );
}

/** The order a bill this device knows is on. */
export function orderOfBill(billId: string): string | undefined {
  return state.billOrder[billId];
}

// A merge the edge committed, answered or found by a re-read (ADR-0204): the absorbed bills close.
// Undoing a split is a merge, never an edit (ADR-0128 decision 10).
export function applyMerged(absorbed: readonly string[]): void {
  setState(
    produce((draft) => {
      for (const id of absorbed) {
        closeBill(draft, id);
      }
    }),
  );
}

export async function settle(
  billId: string,
  payments: PaymentRequest[],
  buyer?: BuyerRequest,
): Promise<BillResponse> {
  const response = await api.settleBill(billId, { payments, buyer, ...ownOverride() });
  applySettled(billId, response);
  return response;
}

// A settle the edge committed, whether it answered or a re-read found it later (ADR-0204): the bill
// leaves its table, and the table takes the state the edge gave it.
export function applySettled(billId: string, response: BillResponse): void {
  setState(
    produce((draft) => {
      const closed = closeBill(draft, billId);
      if (closed === null) {
        return;
      }
      if (closed.stillOpen === 0) {
        delete draft.paidPart[closed.table];
      } else {
        draft.paidPart[closed.table] = true;
      }
      // The edge's answer, not this device's guess: it knows every part, including one opened on
      // another till a moment ago.
      if (response.table_state !== undefined) {
        draft.tableState[closed.table] = response.table_state;
      }
    }),
  );
}
