// The pay pad's own state: the tip, and what the guest hands over. The table's pay screen
// (`../screens/Pay.tsx`) and the counter's (`../screens/Takeaway.tsx`) hold one each, so both work out
// the change, the tip keys and what a tender records in the same way. It holds nothing the edge
// decides: `total` and `due` are the edge's figures, and the change is what the operator sees as they
// tap, before the settle records its own (`change_given`), which the receipt carries.

import { type Accessor, createSignal } from "solid-js";

import type { PaymentRequest } from "../api/schemas";
import { money, parseWhole, percentOf, quickCashFor } from "../lib/money";
import { spendableTipKeys } from "./pay-figures";
import { cashDenominations, cashRoundingIncrement, currencyExponent, tipPercents } from "./store";

export function usePayPad(figures: {
  /** The whole bill, in minor units: what the tip keys are a share of. */
  readonly total: Accessor<number>;
  /** What this payment is for: the bill, or one guest's share of it. */
  readonly due: Accessor<number>;
  /** The bill's own currency rather than the store's, from the edge's figure. */
  readonly currency: Accessor<string>;
}) {
  // The quick key tapped, or null for nothing chosen, which a settle reads as the exact amount.
  const [tender, setTender] = createSignal<number | null>(null);
  // "Other amount": the cashier types what the guest handed over, for the pile no quick key names.
  // A string, because a half-typed figure must stay as typed, and only read while the pad is open, so
  // tapping a quick key again puts that key back in charge.
  const [typing, setTyping] = createSignal(false);
  const [typedText, setTypedText] = createSignal("");
  // Zero rather than null: there is no difference between "no tip" and "a tip of nothing".
  const [tip, setTip] = createSignal(0);

  /** The sale this payment is for, plus the tip: what the guest hands over at the least. */
  const owed = () => figures.due() + tip();
  /** The typed figure, or null where the till cannot read it. */
  const typedTender = () => parseWhole(typedText(), currencyExponent());
  const offered = () => (typing() ? typedTender() : tender());
  // The tip comes out of the change, not out of the bill: the guest hands over one amount, the sale
  // takes its total and the tip is what is left behind on purpose. Subtracting it here is what makes
  // the figure on screen the one the edge records (roadmap B1.3).
  const change = () => {
    const handed = offered();
    return handed !== null && handed >= owed() ? handed - owed() : 0;
  };
  // How much a typed figure falls short of what is owed, or null when it covers it or nothing is typed
  // yet. Shown, not only refused: "not enough" without the gap sends a cashier back to the guest to do
  // the subtraction the till could have done.
  const shortBy = () => {
    const typed = typing() ? typedTender() : null;
    return typed !== null && typed < owed() ? owed() - typed : null;
  };

  const payment = (method: PaymentRequest["method"], handed: number): PaymentRequest => ({
    method,
    tendered: money(figures.currency(), handed),
    applied_to_bill: money(figures.currency(), figures.due()),
    tip: money(figures.currency(), tip()),
  });
  // A figure already typed survives a quick key closing the pad and "Other amount" opening it again,
  // so a cashier who changes their mind twice does not type it twice.
  const choose = (amount: number) => {
    setTyping(false);
    setTender(amount);
  };
  /** Drops what was handed over; the tip stays. */
  const clearTender = () => {
    setTender(null);
    setTyping(false);
    setTypedText("");
  };

  return {
    tender,
    typing,
    typedText,
    setTypedText,
    tip,
    setTip,
    typedTender,
    change,
    shortBy,
    /** A typed tender the edge would refuse: unreadable, or less than is owed. */
    invalid: () => typing() && (typedTender() === null || shortBy() !== null),
    typeTender: () => setTyping(true),
    choose,
    clearTender,
    /** Drops the tip as well: nothing chosen for one guest reaches the next. */
    clear: () => {
      clearTender();
      setTip(0);
    },
    /**
     * The store's own tip keys, in its order (ADR-0160 decision 2), each a share of the whole bill.
     * `percentOf` rounds to a whole minor unit as the edge does: a fraction of one is refused by the
     * edge at the settle, with the guest's money already on the counter. Whole is not yet spendable,
     * so where the store's country rounds its cash the keys round with it, unless that would leave a
     * dead or a duplicate key on a small bill (`spendableTipKeys`).
     */
    tipKeys: () =>
      spendableTipKeys(tipPercents().map((percent) => percentOf(figures.total(), percent)), cashRoundingIncrement()),
    /**
     * The exact amount, plus the store's banknotes that would cover it (roadmap E5). Keyed on the sale
     * plus the tip: a note that covers only the sale could not settle.
     */
    quickCash: () => [owed(), ...quickCashFor(cashDenominations(), owed())],
    /** Cash as handed over; no note chosen means exactly the sale plus the tip. */
    cash: () => payment("PAYMENT_METHOD_CASH", offered() ?? owed()),
    /** A tender of exactly the sale plus the tip, with no change to give: a card or a transfer. */
    exactly: (method: PaymentRequest["method"]) => payment(method, owed()),
  };
}
