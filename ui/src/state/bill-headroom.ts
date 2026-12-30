// What is left on the bill under the person's discount ceiling, for the discount panel
// ([ADR-0325](../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md)).
//
// The figure is `../lib/discount-headroom`'s; this holds where its two inputs come from. The ceiling
// is the session's (ADR-0313). The bill's discounts so far are the last the edge said while the panel
// is open — read as it opens where the screen holds no bill answer, and read again after a refusal,
// since another device may have discounted the same bill — else the screen's own bill answer, which
// every discount, comp and bill read carries as `manual_discount_total`. The edge decides; this only
// lets the panel word the rule and ask for the manager before sending.

import { createSignal, type Accessor } from "solid-js";

import { api } from "../api/client";
import { discountHeadroom, offersHeadroom, wholeHeadroom } from "../lib/discount-headroom";
import { discountCeiling } from "./permissions";
import { state as store, wholeUnit } from "./store";

export function useBillHeadroom(options: {
  billId: Accessor<string | null>;
  /** The bill's `manual_discount_total` in minor units, where the screen holds its answer. */
  discounted?: Accessor<number | null>;
}) {
  const [seen, setSeen] = createSignal<number | null>(null);
  // The reason of a discount the edge refused for want of a manager, which "apply what is left
  // instead" sends again with the smaller amount (ADR-0325 decision 3); null otherwise.
  const [refusedWith, setRefusedWith] = createSignal<string | null>(null);
  let sentWith: string | null = null;
  const headroom = () => discountHeadroom(discountCeiling(), seen() ?? options.discounted?.() ?? null);
  // What the field can be filled with: the headroom in whole units, as an amount is typed.
  const offered = () => wholeHeadroom(headroom(), wholeUnit());
  const offers = (amount: number | null) =>
    store.discountEntry !== "DISCOUNT_ENTRY_RATE" &&
    offersHeadroom(amount, offered(), refusedWith() !== null);
  const redraw = () => {
    const id = options.billId();
    if (id !== null) {
      void api.billCheck(id).then((bill) => setSeen(bill.manual_discount_total?.amount_minor ?? null), () => undefined);
    }
  };
  return {
    headroom,
    offered,
    /** What a typed amount is held to: what is left, or the ceiling from an edge too old to say. */
    limit: () => headroom() ?? discountCeiling(),
    refusedWith,
    /**
     * Whether to offer "apply what is left instead" for a typed amount (null for a percentage). A
     * store that takes only a percentage refuses an amount, so it is not offered there.
     */
    offers,
    /**
     * "Apply what is left instead" (ADR-0325 decision 3): the headroom in whole units, as an
     * amount, never a clipped rate. `fill` makes it the typed amount, in whole units, which is within what is left and so goes
     * through alone; after a refusal `send` sends it at once with the refused discount's reason, and
     * before sending, the reason the cashier then taps does.
     */
    take: (amount: number | null, fill: (left: number) => void, send: (reasonCodeId: string) => void) => {
      const left = offered();
      const unit = wholeUnit();
      const reason = refusedWith();
      if (offers(amount) && left !== null && unit !== null) {
        fill(left / unit);
        if (reason !== null) {
          send(reason);
        }
      }
    },
    /** A discount is sent citing this reason. */
    sending: (reasonCodeId: string) => {
      sentWith = reasonCodeId;
      setRefusedWith(null);
    },
    /** The edge refused it; `forManager` when for the missing override, sent without a manager. */
    refused: (forManager: boolean) => {
      redraw();
      setRefusedWith(forManager ? sentWith : null);
    },
    /** The panel opened: read the bill unless the screen holds its answer. */
    opened: () => {
      if (options.discounted === undefined) {
        redraw();
      }
    },
    closed: () => {
      setSeen(null);
      setRefusedWith(null);
    },
  };
}
