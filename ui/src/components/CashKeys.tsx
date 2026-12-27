// The pay screen's cash keys (`../screens/Pay.tsx`): **Exact**, a key for the smallest pile of each
// published note that covers what is owed, and **Other amount**. Exact takes the cash for exactly what
// is owed, the sale plus any tip, in its one tap (ADR-0321 decision 8, ADR-0336); a note key chooses
// the tender and **Take cash**, which stays on the screen, takes it. Every key waits for the edge's
// figure, and Exact also for any act already out. Each is the kit's `TenderKey`: Exact carries the
// amount it takes as its second line, so its label always says what it takes.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import { money } from "../lib/money";
import { formatAmount } from "../state/store";
import { TenderKey } from "../kit/TenderKey";

// The counter (`../screens/Takeaway.tsx`) draws the same keys, so the key behaves alike on both
// screens: it waits there until the order's bill is open on the edge (ADR-0336 decision 2).
export function CashKeys(props: {
  /** What is owed, then the note piles that cover it, in minor units. */
  readonly amounts: readonly number[];
  /** Exactly what is owed, the sale plus any tip chosen: the key for it reads Exact and pays. */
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
  const chosen = (amount: number) => !props.typing && props.tender === amount;
  return (
    <fieldset class="grid min-w-0 grid-cols-2 gap-2" disabled={props.waiting} data-outcome="quick-cash">
      <For each={props.amounts}>
        {(amount) => (
          <Show
            when={amount === props.due}
            fallback={
              <TenderKey label={formatAmount(money(props.currency, amount))} selected={chosen(amount)} data-step="setTender" onClick={() => props.setTender(amount)} />
            }
          >
            <TenderKey
              label={t("pay.exact")}
              amount={formatAmount(money(props.currency, amount))}
              selected={chosen(amount)}
              disabled={props.busy}
              data-step="payExact"
              onClick={() => props.payExact(amount)}
            />
          </Show>
        )}
      </For>
      <TenderKey label={t("pay.other_amount")} selected={props.typing} expanded={props.typing} data-step="typeTender" onClick={() => props.typeTender()} />
    </fieldset>
  );
}
