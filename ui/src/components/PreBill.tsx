// One bill's pre-bill, on the pay screen and the counter's pad: the check on paper for the guest who
// wants to read it before paying, unnumbered and marked as not a receipt (on a split table, their own
// part), what came of it, and when the bill's check last printed. A store may take payment only once a
// check of the bill as it stands has printed (ADR-0218), so every pad that takes money offers it.

import { Show, createSignal } from "solid-js";

import { api } from "../api/client";
import type { CheckResponse } from "../api/schemas";
import { t } from "../i18n";
import { printOutcomeKey } from "../lib/print";
import { can } from "../state/permissions";
import { createPrint } from "../state/print-writes";
import { PrintedCheck } from "./PrintedCheck";

export function PreBill(props: {
  readonly billId: string | null;
  /** What the bill comes to, or null until the edge has said. */
  readonly check: CheckResponse | null;
  /** The screen's error line. */
  readonly report: (message: string | null) => void;
  /** Reads the bill again, which now carries its printed check. */
  readonly onPrinted: () => void;
}) {
  // What came of the last press, or null before the first.
  const [outcome, setOutcome] = createSignal<string | null>(null);
  const print = createPrint((message) => props.report(message));
  const printPreBill = async (billId: string) => {
    setOutcome(null);
    await print.run("billing.check.print", () => api.printBillCheck(billId), (printed) => {
      setOutcome(printed.prints[0] ?? null);
      props.onPrinted();
    });
  };
  return (
    <>
      {/* Before any money is taken: once a payment is against the bill, the guest has agreed the
          figure and the receipt is the paper that follows. */}
      <Show when={(props.check?.payments ?? []).length === 0 && can("billing.bill.open")}>
        <button
          type="button"
          class="mt-2 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted disabled:opacity-50"
          disabled={props.billId === null || props.check === null || print.printing()}
          data-outcome="bill-pre-bill"
          onClick={() => props.billId !== null && void printPreBill(props.billId)}
        >
          {t(print.printing() ? "common.sending" : "order.pre_bill")}
        </button>
      </Show>
      <Show when={outcome()}>
        {(came) => (
          <p class="mt-1 text-sm text-ink-muted" role="status" data-outcome="bill-pre-bill-print">
            {t(printOutcomeKey(came(), "order.pre_bill_printed"))}
          </p>
        )}
      </Show>
      <PrintedCheck printed={props.check?.check_printed} class="mt-1" />
    </>
  );
}
