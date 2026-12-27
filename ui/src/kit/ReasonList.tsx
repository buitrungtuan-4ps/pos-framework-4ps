// The store's reasons for an act, where choosing one commits it (ADR-0115, ADR-0320 decision 5,
// `docs/ui-ux.md` §2). It sits in a sheet's pinned footer in place of a primary button: a void, a
// comp, a discount or a bill's void is sent by the tap that names why, so asking for a reason costs
// the act no extra tap.
//
// The list offers only what the caller passes, which is what the store published for this act, so
// it cannot offer a reason the edge would refuse. `disabled` holds every reason while the act is not
// ready to send (no manager typed where one is asked, no amount, an act already out), because a
// reason that could only bring back a refusal teaches the operator the till is unreliable.
//
// Pure: the reasons' names and the group's label come from the caller; the press is painted from
// `data-pressed` (`packages/ui-kit/src/press.ts`), as the kit's `Button` paints it.

import { For, type JSX } from "solid-js";

import { createPress } from "../../../packages/ui-kit/src/press";

/** One reason as the list draws it: the id the act cites, the name the store gave it. */
export interface ReasonChoice {
  readonly id: string;
  readonly label: string;
}

const ROW =
  "min-h-touch rounded-token border border-line bg-surface px-3 text-start touch-manipulation disabled:opacity-50 data-pressed:bg-surface-raised";

export function ReasonList(props: {
  reasons: readonly ReasonChoice[];
  /** Commits the act with this reason. */
  onChange: (reasonId: string) => void;
  /** Names the group for a screen reader: the question the reasons answer. */
  label: string;
  disabled?: boolean;
  /** Placement only (ADR-0320 decision 5). */
  class?: string;
  /** Put on every reason, for the step gate (ADR-0109). */
  "data-step"?: string;
}): JSX.Element {
  return (
    <div class={`grid grid-cols-2 gap-2 ${props.class ?? ""}`} role="group" aria-label={props.label} data-reason-list="">
      <For each={props.reasons}>
        {(reason) => (
          <button
            ref={createPress()}
            type="button"
            class={ROW}
            disabled={props.disabled === true}
            data-step={props["data-step"]}
            onClick={() => props.onChange(reason.id)}
          >
            {reason.label}
          </button>
        )}
      </For>
    </div>
  );
}

/** The store's reason entries as the list takes them. */
export function reasonChoices(entries: readonly { reason_code_id: string; display_name: string }[]): ReasonChoice[] {
  return entries.map((entry) => ({ id: entry.reason_code_id, label: entry.display_name }));
}
