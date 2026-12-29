// The refusal of an act on a bill. Where the bill's tax rates changed after it opened, it offers the one
// thing that helps: taking the store's current rates (ADR-0355 decision 6), after which the bill's new
// total is on the screen to show the guest.

import { Show } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import { api } from "../api/client";
import type { CheckResponse } from "../api/schemas";
import { t } from "../i18n";
import { reasonMessage } from "../lib/errors";
import { useMoneyAct } from "../state/money-act";
import { ratesChanged, ratesTaken } from "../state/retax";
import { RefusalPanel } from "./RefusalPanel";

export function BillRefusal(props: {
  readonly billId: string | null;
  readonly message: string | null;
  readonly onDismiss: () => void;
  /** What the bill now owes. */
  readonly onRetaxed: (totals: CheckResponse) => void;
}) {
  const act = useMoneyAct<CheckResponse>({
    act: "retax",
    on: () => props.billId,
    // The bill's figures as they are: where its old rates still stand, the edge refuses payment again.
    recheck: async (billId) => ({ committed: await api.billCheck(billId) }),
    committed: (totals) => {
      ratesTaken();
      props.onDismiss();
      props.onRetaxed(totals);
    },
  });
  const retax = (billId: string) => act.run(billId, () => null, () => api.retaxBill(billId));
  return (
    <Show
      when={ratesChanged(props.billId) ? props.billId : null}
      fallback={<RefusalPanel message={props.message} onDismiss={props.onDismiss} />}
    >
      {(billId) => (
        <div class="mt-3 rounded-token border border-danger bg-surface p-3" role="alertdialog" aria-labelledby="rates-changed" data-outcome="rates-changed">
          <p id="rates-changed" class="text-danger">
            {act.refusal() ?? reasonMessage("BILL_RATES_CHANGED")}
          </p>
          <Show
            when={act.refusal() === null}
            fallback={
              <Button class="mt-3 w-full" data-step="dismissRefusal" onClick={act.dismiss}>
                {t("common.dismiss")}
              </Button>
            }
          >
            <Button class="mt-3 w-full" data-step="retaxBill" disabled={act.phase() !== "idle"} onClick={() => void retax(billId())}>
              {t(act.phase() === "idle" ? "pay.take_new_rates" : "common.sending")}
            </Button>
          </Show>
        </div>
      )}
    </Show>
  );
}
