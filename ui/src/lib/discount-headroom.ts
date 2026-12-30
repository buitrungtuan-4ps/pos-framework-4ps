// What a person may still take off one bill without a manager
// ([ADR-0325](../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md)).
//
// The ceiling bounds the sum of a bill's discounts, not each one. The edge sends the person's
// ceiling with the session and the bill's discounts so far, `manual_discount_total`, with every bill
// answer; it does not send the headroom, and its refusal of a discount that crosses the ceiling is
// the same refusal as ever. So the till works the headroom out itself, in integer minor units the
// whole way (ADR-0028): no float, no rounding, nothing to drift from the edge's own figure.
//
// The edge stays the authority. These figures only word the panel and decide whether to ask for the
// manager before sending; another device may have discounted the same bill in between, and the
// edge's answer is what the panel redraws from.

/**
 * `max(0, ceiling − discounted)`: what the person may still take off this bill alone. Null when
 * either figure is unknown — no session read yet, or an edge too old to send the bill's total.
 */
export function discountHeadroom(ceiling: number | null, discounted: number | null): number | null {
  if (ceiling === null || discounted === null) {
    return null;
  }
  return Math.max(0, ceiling - discounted);
}

/**
 * The most a person may type of what is left: the headroom in whole units of the currency, since the
 * field takes no decimals. Null while either is unknown.
 */
export function wholeHeadroom(headroom: number | null, unit: number | null): number | null {
  return headroom === null || unit === null ? null : headroom - (headroom % unit);
}

/** Whether a typed amount, in minor units, needs a manager: strictly above the headroom. */
export function aboveHeadroom(amount: number | null, headroom: number | null): boolean {
  return amount !== null && headroom !== null && amount > headroom;
}

/**
 * Whether to offer "apply the headroom instead": for an amount the headroom does not cover, or after
 * the edge refused a discount for want of a manager (a percentage, whose amount only the edge works
 * out); never when the headroom is zero, where the smaller discount would be no discount.
 */
export function offersHeadroom(amount: number | null, headroom: number | null, refused = false): boolean {
  return headroom !== null && headroom > 0 && (refused || aboveHeadroom(amount, headroom));
}
