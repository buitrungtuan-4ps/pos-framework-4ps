// The pay screen's tip row (`../screens/Pay.tsx`): "no tip" and the store's own keys, each an amount
// already worked out by the screen. In the flow, not behind a button, so a cashier who takes no tip
// taps nothing extra; the tip's own tap is declared as its own task in `../../scripts/step-tasks.mjs`.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import { money } from "../lib/money";
import { formatAmount, tipPercents, tipsEnabled } from "../state/store";

export function TipKeys(props: {
  /** How many equal shares, or null outside an even split; the row goes with a split. */
  readonly ways: number | null;
  /** The tip chosen, in minor units; zero is no tip. */
  readonly tip: number;
  /** The keys' amounts, in the store's order. */
  readonly keys: number[];
  readonly currency: string;
  readonly setTip: (amount: number) => void;
}) {
  // No tip key left to offer, and the row is not drawn: with no amount to type, a lone "No tip"
  // would offer nothing (ADR-0160 decision 2).
  return (
    <Show when={tipsEnabled() && props.ways === null && tipPercents().length > 0}>
      <h2 class="mt-6 mb-2 text-sm font-semibold text-ink-muted">{t("pay.tip")}</h2>
      <div class="grid grid-cols-4 gap-2">
        <button
          type="button"
          class="min-h-touch rounded-token border border-line bg-surface"
          classList={{ "border-accent": props.tip === 0 }}
          onClick={() => props.setTip(0)}
        >
          {t("pay.tip_none")}
        </button>
        <For each={props.keys}>
          {(amount) => (
            <button
              type="button"
              class="min-h-touch rounded-token border border-line bg-surface tabular-nums"
              classList={{ "border-accent": props.tip === amount && amount > 0 }}
              data-step="setTip"
              onClick={() => props.setTip(amount)}
            >
              {formatAmount(money(props.currency, amount))}
            </button>
          )}
        </For>
      </div>
    </Show>
  );
}
