// The pay screen's cash tender (`../screens/Pay.tsx`): the cash keys the screen passes in
// (`./CashKeys`), "Other amount"'s pad, the change, and **Take cash**. Every figure is worked out by
// the screen; this draws them.
//
// Every key waits for the edge's figure, and so does the confirm, whose "Exact" is nothing until the
// figure lands. Before it lands the amount owed reads as nothing, and a tap then would ask the edge
// to settle for nothing — which it refuses, with the guest's money already on the counter.

import { Show, type JSX } from "solid-js";

import { t } from "../i18n";
import { money } from "../lib/money";
import { formatAmount } from "../state/store";
import { Keypad } from "./Keypad";

export function CashTender(props: {
  /** The cash keys (`./CashKeys`), drawn under the heading. */
  readonly children: JSX.Element;
  readonly currency: string;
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
  readonly setTypedText: (next: string) => void;
  readonly payCash: () => void;
}) {
  return (
    <>
      <h2 class="mt-6 mb-2 text-sm font-semibold text-ink-muted">{t("pay.cash")}</h2>
      {props.children}
      <Show when={props.typing}>
        <TypedTender text={props.typed === null ? "—" : formatAmount(money(props.currency, props.typed ?? 0))} />
        <Keypad value={props.typedText} onChange={props.setTypedText} target="typed-tender" data-step="tenderKeypad" />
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

/**
 * The amount handed over, as typed: the field the pad types into, marked as its target
 * (`../kit/Keypad.tsx`). The pay screen has one such field, so the pad is bound to it whenever it
 * is open.
 */
function TypedTender(props: { text: string }) {
  return (
    <>
      <p id="typed-tender-label" class="mt-3 text-sm text-ink-muted">{t("pay.tendered")}</p>
      <output
        id="typed-tender"
        aria-labelledby="typed-tender-label"
        class="block rounded-token border border-focus bg-surface px-2 text-2xl font-semibold tabular-nums"
        data-bound=""
        data-outcome="typed-tender"
      >
        {props.text}
      </output>
    </>
  );
}
