// A preset on the pay screen (`docs/ui-ux.md` §3, migration plan step 3.2): a cash key, a tip key,
// **Other amount**. Its label is the choice the cashier makes ("Exact", "10%"), and where the choice
// stands for a figure, that figure is its second line, so the amount that will be charged is on the
// key itself rather than worked out in a head. A key whose choice *is* the figure (a note pile) has
// no second line.
//
// The chosen key is filled in the selection tint with a check in its corner (`./Chosen.tsx`), and says
// so as `aria-pressed` and `data-selected`, so the choice is never colour alone.
//
// Pure, as the kit's rule asks: it holds no words and formats nothing. The caller passes the label
// and the amount already formatted (`formatAmount`, integer minor units underneath).

import { Show, type JSX } from "solid-js";

import { Check, chosen } from "./Chosen";

export function TenderKey(props: {
  /** The choice, in the operator's language: "Exact", "10%", or a figure. */
  readonly label: string;
  /** The amount the choice stands for, already formatted; omitted where the label is the figure. */
  readonly amount?: string | undefined;
  /** This key is the one chosen; omitted where the key is an act, not a choice. */
  readonly selected?: boolean;
  readonly disabled?: boolean;
  /** For a key that opens something (Other amount's pad): whether it is open, said in place of pressed. */
  readonly expanded?: boolean;
  /** Placement only (`docs/ui-ux.md` §2). */
  readonly class?: string;
  readonly "data-step"?: string;
  readonly onClick: () => void;
}): JSX.Element {
  return (
    <button
      type="button"
      class={`relative flex min-h-touch flex-col items-center justify-center rounded-token border px-2 py-1 tabular-nums disabled:opacity-50 ${chosen(props.selected === true)} ${props.class ?? ""}`}
      aria-pressed={props.expanded === undefined ? props.selected : undefined}
      aria-expanded={props.expanded}
      data-selected={props.selected === true ? "" : undefined}
      data-tender-key=""
      data-step={props["data-step"]}
      disabled={props.disabled}
      onClick={() => props.onClick()}
    >
      <Show when={props.selected}>
        <Check corner />
      </Show>
      <span data-tender-label="">{props.label}</span>
      <Show when={props.amount}>
        {(amount) => (
          <span class={`text-xs font-normal ${props.selected === true ? "" : "text-ink-muted"}`} data-tender-amount="">
            {amount()}
          </span>
        )}
      </Show>
    </button>
  );
}
