// Waiving a fee from the order screen's check (ADR-0159 decision 5, `../screens/Order.tsx`), on the
// one bill open on it: the pay screen's own panel and money act (`./FeeWaivePanel`,
// `../state/reduction-acts`), so a waive the edge did not answer is asked about here too rather than
// called failed (ADR-0204). Mounted for its bill, panel open or not, so it outlives the panel.

import { createEffect, on, onCleanup, onMount } from "solid-js";

import type { FeeLine } from "../api/schemas";
import { asksApprover } from "../state/permissions";
import { useWaiveAct, waiveRefusal } from "../state/reduction-acts";
import { createApprover } from "./ApproverFields";
import { FeeWaivePanel } from "./FeeWaivePanel";

export function OrderFeeWaive(props: {
  readonly billId: string;
  /** The fee whose waive is being reasoned about, or null with the panel shut. */
  readonly fee: FeeLine | null;
  /** The edge waived a fee: its name, or undefined for one asked for before the screen was left. */
  readonly onWaived: (name: string | undefined) => void;
  readonly closeWaive: () => void;
  readonly leave: () => void;
}) {
  const approver = createApprover();
  let name: string | undefined;
  // An answer that lands once the screen is on another bill changes nothing there.
  let here = true;
  onCleanup(() => (here = false));
  const act = useWaiveAct(() => here && props.onWaived(name));
  onMount(() => act.resume(props.billId));
  // A badge and PIN never outlive the panel they were typed on.
  createEffect(on(() => props.fee, (fee) => fee === null && approver.clear()));
  const asks = () => asksApprover("billing.fee.waive");
  const send = (reasonCodeId: string) => {
    const fee = props.fee;
    const approval = asks() ? approver.approval() : undefined;
    if (fee !== null) {
      name = fee.display_name;
      act.send(props.billId, fee.fee_id, reasonCodeId, approval, () => waiveRefusal({ waivable: fee.waivable, asks: asks(), approval }));
    }
  };
  return (
    <FeeWaivePanel
      fee={props.fee}
      asks={asks()}
      ready={!asks() || approver.typed()}
      approver={approver}
      act={act}
      waiveFeeReason={send}
      closeWaive={props.closeWaive}
      leave={props.leave}
    />
  );
}
