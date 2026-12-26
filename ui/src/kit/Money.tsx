// An amount on the screen (`docs/ui-ux.md` §2, migration plan step 2.7): the one way the kit draws
// money. The figure is the shared integer formatter's (`packages/shared/format/money.js`, ADR-0322),
// read off the integer's digits, so it cannot differ from the amount it came from, and it is set in
// tabular figures, so a column of totals lines up and a changing total does not jitter.
//
// Pure, as the kit's rule asks: it reads no store. The caller passes the amount and the store's
// `moneyStyle()`, which pairs the currency's decimals with the store's published marks and symbol.
// `class` is for placement only; the figure's size and colour come from where it sits.

import type { JSX } from "solid-js";

import { formatMoney, type Money as Amount, type MoneyStyle } from "../lib/money";

export function Money(props: {
  /** An integer in the currency's minor unit (ADR-0028). */
  readonly amount: Amount;
  /** How the store writes money: `moneyStyle()` from the store. */
  readonly moneyStyle: MoneyStyle;
  /** Placement only (`docs/ui-ux.md` §2). */
  readonly class?: string;
}): JSX.Element {
  return <span class={`tabular-nums ${props.class ?? ""}`}>{formatMoney(props.amount, props.moneyStyle)}</span>;
}
