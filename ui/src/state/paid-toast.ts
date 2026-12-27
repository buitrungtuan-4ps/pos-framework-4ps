// The floor's "Paid" toast (ADR-0339 decision 3): the bill a settle just closed, for as long as the
// toast says so. One bill, never a queue: a new settle replaces the last, and the toast leaves by
// itself, on its dismiss, or with the next settle.

import { createSignal } from "solid-js";

import type { BillResponse } from "../api/schemas";
import { settledQuietly } from "./settle-act";
import { openBillsFor } from "./store";

/** How long the toast stays once nothing holds it. */
export const PAID_TOAST_MS = 10_000;

const [paidBill, setPaidBill] = createSignal<string | null>(null);
let leaving: ReturnType<typeof setTimeout> | undefined;

/** The bill the toast is about, or null while there is none. */
export { paidBill };

/** Shows the toast for `billId` and starts its time again; null takes it away. */
export function showPaid(billId: string | null): void {
  clearTimeout(leaving);
  setPaidBill(billId);
  if (billId !== null) {
    leaving = setTimeout(() => setPaidBill(null), PAID_TOAST_MS);
  }
}

/** Keeps the toast while it has focus or the pointer, or a copy is printing. */
export function holdPaid(): void {
  clearTimeout(leaving);
}

/** Starts the toast's time again once nothing holds it. */
export function releasePaid(): void {
  showPaid(paidBill());
}

/**
 * Shows the toast for a bill just settled on `tableId` with `change` handed back, where that settle
 * leaves the pay screen nothing to say (ADR-0339 decision 1), and says whether it did: the caller
 * goes to the floor, or keeps its settled panel. The bill itself may still be listed open on the
 * table at this instant, so it is not counted as another.
 */
export function announcePaid(bill: BillResponse, change: number, tableId: string): boolean {
  const quiet = settledQuietly(bill, change, openBillsFor(tableId).some((id) => id !== bill.bill_id));
  if (quiet) {
    showPaid(bill.bill_id);
  }
  return quiet;
}
