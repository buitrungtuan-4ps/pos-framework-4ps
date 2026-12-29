// Waiving a fee from the order screen's check (ADR-0159 decision 5, `../screens/Order.tsx`): the
// reasons the store publishes for a waive, and the manager's badge and PIN where the person needs an
// approver, the reasons disabled until it is typed — the void's shape, beside the check it changes.
// The pay screen's own is `./FeeWaivePanel.tsx`, which also follows the act's phase.

import { For, Show } from "solid-js";

import type { FeeLine, ReasonCodeEntry } from "../api/schemas";
import { reveal } from "../lib/reveal";
import { t } from "../i18n";
import { ApproverFields } from "./ApproverFields";

export function OrderFeeWaive(props: {
  readonly fee: FeeLine;
  /** Whether the waive asks for an approver. */
  readonly asks: boolean;
  readonly approverCode: string;
  readonly approverPin: string;
  readonly onApproverCode: (code: string) => void;
  readonly onApproverPin: (pin: string) => void;
  readonly reasons: readonly ReasonCodeEntry[];
  /** Whether a reason may be chosen: no approver asked for, or one typed. */
  readonly ready: boolean;
  readonly waiveFeeReason: (reasonCodeId: string) => void;
  readonly closeWaive: () => void;
}) {
  return (
    <div ref={reveal} class="mt-3 rounded-token border border-line bg-surface p-3">
      <h2 class="font-semibold">{t("order.waive_title", { fee: props.fee.display_name })}</h2>
      <Show when={props.asks}>
        <p class="mt-1 text-sm text-ink-muted">{t("order.waive_manager")}</p>
        <ApproverFields
          id="waive-fee-approver"
          code={props.approverCode}
          pin={props.approverPin}
          onCode={props.onApproverCode}
          onPin={props.onApproverPin}
          codeLabel={t("order.approver_code")}
          pinLabel={t("order.approver_pin")}
        />
      </Show>
      <p class="mt-3 text-sm text-ink-muted">{t("order.waive_reason")}</p>
      <div class="mt-2 grid grid-cols-2 gap-2">
        <For each={props.reasons}>
          {(reason) => (
            <button
              type="button"
              class="min-h-touch rounded-token border border-line bg-surface px-3 text-start disabled:opacity-50"
              disabled={!props.ready}
              data-step="waiveFeeReason"
              onClick={() => void props.waiveFeeReason(reason.reason_code_id)}
            >
              {reason.display_name}
            </button>
          )}
        </For>
      </div>
      <button
        type="button"
        class="mt-3 min-h-touch rounded-token border border-line px-3 text-sm"
        onClick={() => props.closeWaive()}
      >
        {t("common.cancel")}
      </button>
    </div>
  );
}
