// The settled block of the pay screen (`../screens/Pay.tsx`): what a pay flow has to reach, and what
// an undeclared extra tap would stop it reaching (ADR-0109). The gapless receipt number, the change
// to hand back, what became of the receipt and the drawer, a copy for the guest who asks, and the way
// on: the table's next open bill where it was split, otherwise the floor.

import { Show } from "solid-js";
import { useNavigate } from "@solidjs/router";

import type { BillResponse, ReprintResponse } from "../api/schemas";
import { t } from "../i18n";
import { money } from "../lib/money";
import { printOutcomeKey } from "../lib/print";
import { takeFocus } from "../lib/take-focus";
import { receiptPrintKey } from "../state/pay-figures";
import { can } from "../state/permissions";
import { invoiceLine, receiptLine } from "../state/settle-act";
import { formatAmount, openBillFor, openBillsFor } from "../state/store";

export function PaySettled(props: {
  /** The bill as the settle left it. */
  readonly bill: BillResponse;
  /** The change handed back on the settle, summed over its payments, in minor units. */
  readonly change: number;
  readonly currency: string;
  readonly tableId: string;
  /** A print is out. */
  readonly printing: boolean;
  /** What came of the last copy printed, or null before the first. */
  readonly copy: ReprintResponse | null;
  readonly error: string | null;
  readonly printAgain: (billId: string) => Promise<void>;
  readonly nextBill: (billId: string) => void;
}) {
  const navigate = useNavigate();
  return (
    <div ref={takeFocus} role="region" aria-labelledby="settled-title" aria-describedby={props.change > 0 ? "settled-change" : undefined} class="mt-6 rounded-token border border-line bg-surface p-4" data-outcome="settled">
      <p id="settled-title" class="text-lg font-semibold text-ok">{t("pay.settled")}</p>
      <p class="mt-2 tabular-nums">
        {receiptLine(props.bill)}
      </p>
      <Show when={invoiceLine(props.bill)}>
        {(line) => <p class="mt-1 text-sm tabular-nums text-ink-muted" data-outcome="einvoice">{line()}</p>}
      </Show>
      {/* The change is what the cashier acts on next, so it is the largest figure here (UX-15). */}
      <Show when={props.change > 0}>
        <p id="settled-change" class="mt-3 text-sm text-ink-muted">{t("pay.change")}<span class="block text-2xl font-semibold text-ink tabular-nums" data-outcome="change-due">{formatAmount(money(props.currency, props.change))}</span></p>
      </Show>
      <Show when={props.bill.print_receipt}>
        <p
          class="mt-1 text-sm"
          classList={{
            "text-ink-muted":
              props.bill.receipt_print === undefined || props.bill.receipt_print === "PRINTED",
            "text-danger":
              props.bill.receipt_print !== undefined && props.bill.receipt_print !== "PRINTED",
          }}
        >
          {t(receiptPrintKey(props.bill.receipt_print))}
        </p>
      </Show>
      {/*
        A drawer that should have sprung and did not (ADR-0165). A store with no drawer marked
        says nothing here: `NO_DRAWER` is its ordinary state, not news for the cashier.
      */}
      <Show when={props.bill.drawer_open === "DRAWER_UNAVAILABLE"}>
        <p class="mt-1 text-sm text-danger" role="status" data-outcome="drawer-unavailable">
          {t("pay.drawer_unavailable")}
        </p>
      </Show>
      <Show when={can("billing.receipt.reprint")}>
      <button
        type="button"
        class="mt-3 min-h-touch w-full rounded-token border border-line text-sm"
        data-step="printAgain"
        disabled={props.printing}
        onClick={() => void props.printAgain(props.bill.bill_id)}
      >
        {t(props.printing ? "common.sending" : "pay.print_again")}
      </button>
      </Show>
      <Show when={props.copy}>
        {(printed) => (
          <p class="mt-1 text-sm text-ink-muted" role="status" data-outcome="receipt-reprinted">
            {t(printOutcomeKey(printed().receipt_print, "pay.copy_printed"), {
              number: printed().copy_number,
            })}
          </p>
        )}
      </Show>
      <Show when={props.error}>
        {(message) => (
          <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
            {message()}
          </p>
        )}
      </Show>
      {/*
        A split table's next guest (ADR-0128). The table waits for the last part, so the pay
        screen offers it straight away rather than sending the cashier back through the order.
      */}
      <Show when={openBillFor(props.tableId)}>
        {(next) => (
          <button
            type="button"
            class="mt-4 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink"
            data-step="nextBill"
            onClick={() => props.nextBill(next())}
          >
            {t("pay.next_bill", { count: openBillsFor(props.tableId).length })}
          </button>
        )}
      </Show>
      <button
        type="button"
        class="mt-4 min-h-touch w-full rounded-token font-semibold"
        classList={{
          "bg-primary text-primary-ink": openBillFor(props.tableId) === undefined,
          "border border-line": openBillFor(props.tableId) !== undefined,
        }}
        onClick={() => navigate("/")}
      >
        {t("pay.back_floor")}
      </button>
    </div>
  );
}
