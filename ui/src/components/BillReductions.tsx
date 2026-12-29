// Taking money off a bill and voiding it, for the counter's pay pad (UX-10): the table pay screen's
// own two panels (`./DiscountPanel`, `./VoidBillPanel`), each behind its button, under one manager's
// badge and PIN.
//
// The table pay screen draws the two buttons itself, because the step gate resolves a declared tap
// in the screen's own file (ADR-0109). The counter declares no tap for either, so its pad takes
// both, buttons and panels, from here. A split stays the table's: a walk-in is one guest's bill.

import { Show, type Accessor } from "solid-js";

import type { CheckResponse } from "../api/schemas";
import type { usePayActs } from "../state/pay-acts";
import { t } from "../i18n";
import { can } from "../state/permissions";
import { reasonsFor } from "../state/store";
import { PendingSettle } from "./PendingSettle";
import type { Approver } from "./ApproverFields";
import { DISCOUNT, DiscountPanel, useDiscount } from "./DiscountPanel";
import { WhyNoReason } from "./StoreData";
import { VOID_BILL, VoidBillPanel, type useVoidBill } from "./VoidBillPanel";

export function BillReductions(props: {
  billId: Accessor<string | null>;
  currency: Accessor<string>;
  /** The screen's error line. */
  report: (message: string | null) => void;
  /** The bill as the edge re-priced it after a discount. */
  onApplied: (totals: CheckResponse) => void;
  /**
   * The pad's money acts, the void among them (ADR-0196, ADR-0204): pending until the edge answers,
   * and holding the tenders meanwhile. A refusal is said here while the void's sheet is open over the
   * screen, and by the screen otherwise.
   */
  acts: Pick<ReturnType<typeof usePayActs>, "pending" | "refusal" | "dismiss">;
  voiding: ReturnType<typeof useVoidBill>;
  approver: Approver;
  /** Leaves a void the store server has not answered, to be looked up later. */
  onLeave: () => void;
}) {
  const { approver, voiding } = props;
  const voidOut = () => {
    const out = props.acts.pending();
    return out?.act === "void" ? out : null;
  };
  const discount = useDiscount({
    billId: props.billId,
    currency: props.currency,
    approver,
    report: props.report,
    onApplied: (totals) => props.onApplied(totals),
  });
  // One panel at a time, as on the table: opening one puts the other away.
  const askDiscount = () => {
    voiding.closeVoid();
    discount.askDiscount();
  };
  const askVoid = () => {
    discount.closeDiscount();
    voiding.askVoidBill();
  };
  const button =
    "mt-6 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted disabled:opacity-50";

  return (
    <>
      <Show
        when={discount.open()}
        fallback={
          <Show when={can("billing.discount.apply")}>
            <button
              type="button"
              class={button}
              disabled={props.billId() === null || reasonsFor(DISCOUNT).length === 0}
              aria-describedby="why-counter-discount"
              data-outcome="counter-discount"
              onClick={askDiscount}
            >
              {t("pay.discount")}
            </button>
            <WhyNoReason action={DISCOUNT} id="why-counter-discount" />
          </Show>
        }
      >
        <DiscountPanel state={discount} approver={approver} data-step="discountReason" onSubmit={(id) => discount.discountReason(id)} />
      </Show>
      <Show when={voidOut()}>
        {(out) => <PendingSettle act="void" phase={out().phase} amount="" onLeave={() => props.onLeave()} />}
      </Show>
      <Show
        when={voiding.open() && voidOut() === null}
        fallback={
          <Show when={can("billing.bill.void")}>
            <button
              type="button"
              class={button}
              disabled={props.billId() === null || voidOut() !== null || reasonsFor(VOID_BILL).length === 0}
              aria-describedby="why-counter-reasons"
              data-outcome="counter-void"
              onClick={askVoid}
            >
              {t("pay.void")}
            </button>
            <WhyNoReason action={VOID_BILL} id="why-counter-reasons" />
          </Show>
        }
      >
        <VoidBillPanel
          state={voiding}
          approver={approver}
          refusal={props.acts.refusal()}
          onDismiss={props.acts.dismiss}
          data-step="voidBillReason"
          onSubmit={(id) => voiding.voidBillReason(id)}
        />
      </Show>
    </>
  );
}
