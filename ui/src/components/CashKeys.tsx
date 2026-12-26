// The pay screen's cash keys (`../screens/Pay.tsx`): **Exact**, a key for the smallest pile of each
// published note that covers what is owed, and **Other amount**. Exact takes the cash in its one tap
// (ADR-0321 decision 8); a note key chooses the tender and **Take cash**, which stays on the screen,
// takes it. Every key waits for the edge's figure, and Exact also for any act already out.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import { money } from "../lib/money";
import { formatAmount } from "../state/store";

export function CashKeys(props: {
  /** What is owed, then the note piles that cover it, in minor units. */
  readonly amounts: readonly number[];
  /** The sale alone; the first key reads Exact and pays only while nothing is added to it. */
  readonly due: number;
  readonly currency: string;
  /** The key chosen, or null. */
  readonly tender: number | null;
  /** Whether Other amount's keypad is open. */
  readonly typing: boolean;
  /** No figure from the edge yet. */
  readonly waiting: boolean;
  /** An act is out, or its refusal stands. */
  readonly busy: boolean;
  readonly setTender: (amount: number) => void;
  readonly payExact: (amount: number) => void;
  readonly typeTender: () => void;
}) {
  const key = "min-h-touch rounded-token border border-line bg-surface tabular-nums disabled:opacity-50";
  const chosen = (amount: number) => ({ "border-accent": !props.typing && props.tender === amount });
  return (
    <fieldset class="grid min-w-0 grid-cols-2 gap-2" disabled={props.waiting} data-outcome="quick-cash">
      <For each={props.amounts}>
        {(amount) => (
          <Show
            when={amount === props.due}
            fallback={
              <button type="button" class={key} classList={chosen(amount)} data-step="setTender" onClick={() => props.setTender(amount)}>
                {formatAmount(money(props.currency, amount))}
              </button>
            }
          >
            <button type="button" class={key} classList={chosen(amount)} data-step="payExact" disabled={props.busy} onClick={() => props.payExact(amount)}>
              {t("pay.exact")}
            </button>
          </Show>
        )}
      </For>
      <button
        type="button"
        class="min-h-touch rounded-token border border-line bg-surface disabled:opacity-50"
        classList={{ "border-accent": props.typing }}
        aria-expanded={props.typing}
        data-step="typeTender"
        onClick={() => props.typeTender()}
      >
        {t("pay.other_amount")}
      </button>
    </fieldset>
  );
}
