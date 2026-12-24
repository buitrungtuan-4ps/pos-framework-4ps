// The reason picker of a line void (ADR-0115), and of one dish's void off a combo (ADR-0295): a
// title, the manager's badge and PIN where the line has fired, and one button per reason the store
// holds for voiding.
//
// Every entry it offers declares `REASON_ACTION_VOID_LINE`, so what a member of staff can cite is
// what the store published for voiding — the same question the edge asks before it writes the
// event, which is why the list can never offer a reason that would be refused. The badge and PIN
// are typed, not tapped, so the void still costs the two taps `docs/ui-ux.md` §6 allows a rare
// action; the reasons are disabled until both are filled rather than sending a request that can
// only come back `403`.

import { For, Show } from "solid-js";

import type { ReasonCodeEntry } from "../api/schemas";
import { t } from "../i18n";
import { reveal } from "../lib/reveal";
import { ApproverFields } from "./ApproverFields";

export function VoidPanel(props: {
  title: string;
  /** A line under it, such as what voiding one dish of a combo does to the rest. */
  hint?: string;
  /** Whether a manager approves it: the line has gone to the kitchen. */
  needsApproval: boolean;
  approverCode: string;
  approverPin: string;
  onApproverCode: (code: string) => void;
  onApproverPin: (pin: string) => void;
  reasons: readonly ReasonCodeEntry[];
  ready: boolean;
  voidReason: (reasonCodeId: string) => void;
  onCancel: () => void;
}) {
  return (
    <div ref={reveal} class="mt-4 rounded-token border border-line bg-surface p-3">
      <h2 class="font-semibold">{props.title}</h2>
      <Show when={props.hint}>{(hint) => <p class="mt-1 text-sm text-ink-muted">{hint()}</p>}</Show>

      <Show when={props.needsApproval}>
        <p class="mt-1 text-sm text-ink-muted">{t("order.void_manager")}</p>
        <ApproverFields
          id="void-line-approver"
          code={props.approverCode}
          pin={props.approverPin}
          onCode={props.onApproverCode}
          onPin={props.onApproverPin}
          codeLabel={t("order.approver_code")}
          pinLabel={t("order.approver_pin")}
        />
      </Show>

      <p class="mt-3 text-sm text-ink-muted">{t("order.void_reason")}</p>
      <div class="mt-2 grid grid-cols-2 gap-2">
        <For each={props.reasons}>
          {(reason) => (
            <button
              type="button"
              class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
              disabled={!props.ready}
              data-step="voidReason"
              onClick={() => props.voidReason(reason.reason_code_id)}
            >
              {reason.display_name}
            </button>
          )}
        </For>
      </div>

      <button type="button" class="mt-3 min-h-touch rounded-token border border-line px-3 text-sm" onClick={() => props.onCancel()}>
        {t("common.cancel")}
      </button>
    </div>
  );
}
