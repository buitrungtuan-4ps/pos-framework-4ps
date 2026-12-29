// Waiving a fee on the pay screen (ADR-0159 decision 5, `../screens/Pay.tsx`), and from the order
// screen's check (`./OrderFeeWaive`): the reasons the store
// publishes for a waive, and the manager's badge and PIN where the person needs an approver, typed
// rather than tapped, so the act is three taps from the order screen — pay, waive, reason — as the
// discount is. The reasons stay disabled until the approver is typed. A waive still out, or refused,
// with the panel shut, as after its table was left and opened again, is said where the panel was.

import { For, Show } from "solid-js";

import type { FeeLine } from "../api/schemas";
import { t } from "../i18n";
import { reveal } from "../lib/reveal";
import { WAIVE_FEE } from "../state/pay-figures";
import type { WaiveAct } from "../state/reduction-acts";
import { reasonsFor } from "../state/store";
import { ApproverFields, type Approver } from "./ApproverFields";
import { PendingSettle } from "./PendingSettle";
import { RefusalPanel } from "./RefusalPanel";

export function FeeWaivePanel(props: {
  /** The fee whose waive is being reasoned about, or null with the panel shut. */
  readonly fee: FeeLine | null;
  /** Whether the waive asks for an approver. */
  readonly asks: boolean;
  /** Whether a reason may be chosen: no approver asked for, or one typed. */
  readonly ready: boolean;
  readonly approver: Approver;
  readonly act: WaiveAct;
  readonly waiveFeeReason: (reasonCodeId: string) => void;
  readonly closeWaive: () => void;
  /** Leaves a waive the store server has not answered, to be looked up later. */
  readonly leave: () => void;
}) {
  const outcome = () => (
    <>
      <Show when={props.act.phase() !== "idle"}><PendingSettle act="waive" phase={props.act.phase()} amount="" onLeave={props.leave} /></Show>
      <RefusalPanel message={props.act.refusal()} onDismiss={props.act.dismiss} />
    </>
  );
  return (
    <Show when={props.fee} fallback={outcome()}>
      {(fee) => (
        <div ref={reveal} class="mt-3 rounded-token border border-line bg-surface p-3">
          <h2 class="font-semibold">{t("pay.waive_title", { fee: fee().display_name })}</h2>
          <Show when={props.asks}>
            <p class="mt-1 text-sm text-ink-muted">{t("pay.waive_manager")}</p>
            <ApproverFields
              id="waive-fee-approver"
              code={props.approver.code()}
              pin={props.approver.pin()}
              onCode={props.approver.setCode}
              onPin={props.approver.setPin}
              codeLabel={t("pay.approver_code")}
              pinLabel={t("pay.approver_pin")}
            />
          </Show>
          <p class="mt-3 text-sm text-ink-muted">{t("pay.waive_reason")}</p>
          <div class="mt-2 grid grid-cols-2 gap-2">
            <For each={reasonsFor(WAIVE_FEE)}>
              {(reason) => (
                <button
                  type="button"
                  class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
                  disabled={!props.ready || props.act.phase() !== "idle" || props.act.refusal() !== null}
                  data-step="waiveFeeReason"
                  onClick={() => props.waiveFeeReason(reason.reason_code_id)}
                >
                  {reason.display_name}
                </button>
              )}
            </For>
          </div>
          {outcome()}
          <button
            type="button"
            class="mt-3 min-h-touch rounded-token border border-line px-3 text-sm"
            onClick={() => props.closeWaive()}
          >
            {t("common.cancel")}
          </button>
        </div>
      )}
    </Show>
  );
}
