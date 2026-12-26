// The pay screen's cash tender (`../screens/Pay.tsx`): the quick-cash keys, "Other amount" and its
// pad, the change, and **Take cash**. Every figure is worked out by the screen; this draws them.
//
// Every key waits for the edge's figure, and so does the confirm, whose "Exact" is nothing until the
// figure lands. Before it lands the amount owed reads as nothing, and a tap then would ask the edge
// to settle for nothing — which it refuses, with the guest's money already on the counter.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import { money } from "../lib/money";
import { formatAmount } from "../state/store";
import { Keypad } from "./Keypad";

export function CashTender(props: {
  /** What is owed, then the note piles that cover it, in minor units. */
  readonly amounts: readonly number[];
  /** The sale alone; the key for exactly this reads Exact. */
  readonly due: number;
  readonly currency: string;
  /** The key chosen, or null. */
  readonly tender: number | null;
  /** Whether Other amount's pad is open. */
  readonly typing: boolean;
  /** What is typed on the pad, as typed. */
  readonly typedText: string;
  /** The typed figure in minor units, or null when there is none the till can read. */
  readonly typed: number | null;
  /** How much the typed figure falls short of what is owed, or null. */
  readonly shortBy: number | null;
  /** The change to hand back, in minor units. */
  readonly change: number;
  /** No figure from the edge yet. */
  readonly waiting: boolean;
  /** A typed tender the edge would refuse. */
  readonly invalid: boolean;
  /** The tender of the payment act that is out, or null. */
  readonly busy: string | null;
  readonly setTender: (amount: number) => void;
  readonly typeTender: () => void;
  readonly setTypedText: (next: string) => void;
  readonly payCash: () => void;
}) {
  return (
    <>
      <h2 class="mt-6 mb-2 text-sm font-semibold text-ink-muted">{t("pay.cash")}</h2>
      <fieldset class="grid min-w-0 grid-cols-2 gap-2" disabled={props.waiting} data-outcome="quick-cash">
        <For each={props.amounts}>
          {(amount) => (
            <button
              type="button"
              class="min-h-touch rounded-token border border-line bg-surface tabular-nums disabled:opacity-50"
              classList={{ "border-accent": !props.typing && props.tender === amount }}
              data-step="setTender"
              onClick={() => props.setTender(amount)}
            >
              {amount === props.due ? t("pay.exact") : formatAmount(money(props.currency, amount))}
            </button>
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
      <Show when={props.typing}>
        <p class="mt-3 text-sm text-ink-muted">{t("pay.tendered")}</p>
        <p class="text-2xl font-semibold tabular-nums" data-outcome="typed-tender">
          {props.typed === null ? "—" : formatAmount(money(props.currency, props.typed ?? 0))}
        </p>
        <Keypad value={props.typedText} onChange={props.setTypedText} data-step="tenderKeypad" />
        <Show when={props.shortBy}>
          {(gap) => (
            <p class="mt-2 text-sm text-danger" role="status">
              {t("pay.short_by", { amount: formatAmount(money(props.currency, gap())) })}
            </p>
          )}
        </Show>
      </Show>
      <p class="mt-2 text-sm text-ink-muted">{t("pay.change")}: <span class="tabular-nums">{formatAmount(money(props.currency, props.change))}</span></p>
      {/* The cash confirm is anchored to the bottom of the screen: with fees, a typed tender or a
          split open above it, it stays one tap away rather than below the fold. Sticky (`app.css`), a
          direct child of the flow, so it keeps its place in the flow and the reading order. */}
      <div class="sticky bottom-0 mt-4 bg-canvas py-2" data-anchor="bottom">
        <button
          type="button" data-step="payCash" onClick={() => props.payCash()}
          class="min-h-money w-full rounded-token bg-primary text-lg font-semibold text-primary-ink disabled:opacity-50"
          disabled={props.waiting || props.invalid || props.busy !== null}
        >
          {t(props.busy === "PAYMENT_METHOD_CASH" ? "pay.paying" : "pay.take_cash")}
        </button>
      </div>
    </>
  );
}
