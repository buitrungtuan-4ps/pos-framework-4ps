// The floor's "Paid" toast (ADR-0339 decision 3): what a settle with nothing left to say leaves
// behind when the till goes back to the floor. It says the bill is paid and offers a copy of its
// receipt in one tap, the same counted copy as the Today screen's (ADR-0164), then says what came of
// it. It stays while it has focus or the pointer and while a copy is out, and has its own dismiss.
//
// Fixed to the foot of the frame, in the toast layer, over the room rather than in it, so it is in
// view however far the floor is scrolled. On the floor only, so it never covers another screen's
// money acts.

import { Show, createSignal, type JSX } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import { api } from "../api/client";
import type { ReprintResponse } from "../api/schemas";
import { t } from "../i18n";
import { printOutcomeKey } from "../lib/print";
import { holdPaid, paidBill, releasePaid, showPaid } from "../state/paid-toast";
import { can } from "../state/permissions";
import { createPrint } from "../state/print-writes";

function Toast(props: { readonly billId: string }): JSX.Element {
  const [copy, setCopy] = createSignal<ReprintResponse | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const print = createPrint(setError);
  // A copy on its way holds the toast, so its outcome has somewhere to be said.
  const release = () => (print.printing() ? undefined : releasePaid());
  const printAgain = async () => {
    holdPaid();
    await print.run("billing.receipt.reprint", () => api.reprintReceipt(props.billId), setCopy);
    releasePaid();
  };
  return (
    <div class="pointer-events-none fixed inset-x-0 bottom-0 z-(--z-toast) flex justify-center p-3">
      <div
        class="pointer-events-auto flex max-w-full flex-wrap items-center gap-3 rounded-token border border-line bg-surface px-4 py-2 shadow-overlay"
        data-outcome="settled"
        onFocusIn={holdPaid}
        onFocusOut={release}
        onPointerEnter={holdPaid}
        onPointerLeave={release}
      >
        <div class="min-w-0 flex-1">
          <p class="font-semibold text-ok" role="status">{t("pay.settled")}</p>
          <Show when={copy()}>
            {(printed) => (
              <p class="text-sm text-ink-muted" role="status" data-outcome="receipt-reprinted">
                {t(printOutcomeKey(printed().receipt_print, "pay.copy_printed"), { number: printed().copy_number })}
              </p>
            )}
          </Show>
          <Show when={error()}>{(message) => <p class="text-sm text-danger" role="alert">{message()}</p>}</Show>
        </div>
        <Show when={can("billing.receipt.reprint")}>
          <Button data-step="printAgain" busy={print.printing()} onClick={() => void printAgain()}>
            {t("pay.print_again")}
          </Button>
        </Show>
        <Button onClick={() => showPaid(null)}>{t("common.dismiss")}</Button>
      </div>
    </div>
  );
}

/** The toast, while a bill a settle just closed is still being said. A new settle draws it afresh. */
export function PaidToast(): JSX.Element {
  return (
    <Show when={paidBill()} keyed>
      {(billId) => <Toast billId={billId} />}
    </Show>
  );
}
