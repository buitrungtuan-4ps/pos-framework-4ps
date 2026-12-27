// The reason picker of a line void (ADR-0115), and of one dish's void off a combo (ADR-0295): a
// sheet with a title, the manager's badge and PIN where the line has fired, and one button per
// reason the store holds for voiding.
//
// Every entry it offers declares `REASON_ACTION_VOID_LINE`, so what a member of staff can cite is
// what the store published for voiding — the same question the edge asks before it writes the
// event, which is why the list can never offer a reason that would be refused. The badge and PIN
// are typed, not tapped, so the void still costs the two taps `docs/ui-ux.md` §6 allows a rare
// action; the reasons are disabled until both are filled rather than sending a request that can
// only come back `403`.

import { Show } from "solid-js";

import type { ReasonCodeEntry } from "../api/schemas";
import { t } from "../i18n";
import { Button } from "../../../packages/ui-kit/src/Button";
import { ReasonList, reasonChoices } from "../kit/ReasonList";
import { Sheet } from "../kit/Sheet";
import { ApproverFields } from "./ApproverFields";

// A sheet over the screen (`../kit/Sheet.tsx`, migration step 3.3): the manager's fields, where the
// line has fired, above the reasons in its pinned footer, and a reason sends it, as before — the
// owner kept the approval above the reasons rather than as a step after them, so the act stays at
// two taps. Escape, a tap on the scrim and Cancel all close it.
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
  /** The screen's refusal, said at the reasons: nothing under a modal sheet can be read (DS-23). */
  error: string | null;
  onCancel: () => void;
}) {
  return (
    <Sheet
      title={props.title}
      onCancel={() => props.onCancel()}
      data-outcome="void-sheet"
      footer={
        <>
          <p class="text-sm text-ink-muted">{t("order.void_reason")}</p>
          <ReasonList
            class="mt-2"
            label={t("order.void_reason")}
            reasons={reasonChoices(props.reasons)}
            disabled={!props.ready}
            data-step="voidReason"
            onChange={(reason) => props.voidReason(reason)}
          />
          <Show when={props.error}>
            {(message) => (
              <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
                {message()}
              </p>
            )}
          </Show>
          <Button class="mt-3 w-full" onClick={() => props.onCancel()}>
            {t("common.cancel")}
          </Button>
        </>
      }
    >
      <Show when={props.hint}>{(hint) => <p class="text-sm text-ink-muted">{hint()}</p>}</Show>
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
    </Sheet>
  );
}
