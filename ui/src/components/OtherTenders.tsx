// The pay screen's tenders other than cash (`../screens/Pay.tsx`): card, through the terminal where
// the edge has one and by hand where it has none (ADR-0230), and a bank transfer to the store's QR.
// Each is for the exact amount, so there is no note to choose and no change to give, and each waits
// for the edge's figure and for any act already out.

import { Show } from "solid-js";

import { t } from "../i18n";
import { tenderAccepted } from "../state/store";
import { CardParked, type CardTerminal } from "./CardTerminal";

export function OtherTenders(props: {
  readonly card: CardTerminal;
  /** No figure from the edge yet. */
  readonly waiting: boolean;
  /** The tender of the payment act that is out, or null; empty where the screen does not say which. */
  readonly busy: string | null;
  readonly payCard: () => void;
  readonly payQr: () => void;
}) {
  return (
    <div class="mt-4 flex flex-col gap-2">
      {/* Through the card terminal where the edge has one, by hand where it has none (ADR-0230). */}
      <Show when={tenderAccepted("PAYMENT_METHOD_CARD")}>
        <CardParked card={props.card} />
        <Show when={props.card.parked() === null}>
        <button
          type="button"
          class="min-h-touch rounded-token border border-line bg-surface disabled:opacity-50"
          disabled={props.waiting || props.busy !== null || props.card.busy()}
          aria-busy={props.busy !== null || props.card.busy()}
          data-step="payCard"
          onClick={() => props.payCard()}
        >
          {t(props.busy === "PAYMENT_METHOD_CARD" || props.card.busy() ? "pay.paying" : "pay.card")}
        </button>
        </Show>
      </Show>
      {/* Nothing here reaches a bank, which is why the button says the money *arrived*: the cashier
          records it once they have seen it land. */}
      <Show when={tenderAccepted("PAYMENT_METHOD_QR")}>
        <button
          type="button"
          class="min-h-touch rounded-token border border-line bg-surface disabled:opacity-50"
          disabled={props.waiting || props.busy !== null}
          aria-busy={props.busy !== null}
          data-step="payQr"
          onClick={() => props.payQr()}
        >
          {t(props.busy === "PAYMENT_METHOD_QR" ? "pay.paying" : "pay.qr")}
        </button>
        <p class="text-sm text-ink-muted">{t("pay.qr_hint")}</p>
      </Show>
    </div>
  );
}
