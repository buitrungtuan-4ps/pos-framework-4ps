// Voiding a bill before it settles (ADR-0115, §6): the act and its panel, for any screen that takes
// payment on a bill.
//
// Secondary to the tenders on purpose: it is the rare act, and it is the one that needs a second
// person. Always a manager — a bill is money whether or not the kitchen started — so unlike a line
// there is no shape of this the till lets through on its own, unless the store enforces each
// person's own set and the person holds the void directly (ADR-0158).
//
// The reason buttons stay disabled until the manager's badge and PIN are filled, which keeps the void
// at the three taps §6 allows a rare action (pay, void, reason) rather than spending one on a request
// that could only come back `403`.

import { Show, createSignal, type Accessor } from "solid-js";

import { t } from "../i18n";
import { Button } from "../../../packages/ui-kit/src/Button";
import { ReasonList, reasonChoices } from "../kit/ReasonList";
import { Sheet } from "../kit/Sheet";
import { asksApprover } from "../state/permissions";
import type { ApproverRequest } from "../api/schemas";
import { reasonsFor } from "../state/store";
import { ApproverFields, type Approver } from "./ApproverFields";
import { RefusalPanel } from "./RefusalPanel";

// The action voiding a whole bill cites (ADR-0115). A separate action from voiding a line, so a
// store can hold reasons for one and not the other — and the picker offers only the entries that
// declare this one.
export const VOID_BILL = "REASON_ACTION_VOID_BILL";

/** A screen's bill void: whether its panel is open, and the two taps that make it. */
export function useVoidBill(options: {
  billId: Accessor<string | null>;
  approver: Approver;
  /** The screen's error line: cleared when the panel opens. */
  report: (message: string | null) => void;
  /**
   * Sends the void as a money act (`../state/pay-acts`): the screen shows it pending, and closes
   * the panel once the edge commits it.
   */
  voidWith: (reasonCodeId: string, asks: boolean, approval: ApproverRequest | undefined) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const asks = () => asksApprover("billing.bill.void");
  const ready = () => !asks() || options.approver.typed();

  const closeVoid = () => {
    setOpen(false);
    options.approver.clear();
  };

  // The first tap: open the picker. Nothing is written until a reason is chosen — the reason is
  // mandatory, not a question asked afterwards.
  const askVoidBill = () => {
    options.report(null);
    setOpen(true);
  };

  // The second tap: void the bill, citing this reason and the manager standing at the till. The
  // panel stays open on a refusal — a settled bill is refused by the bill machine, and reading why
  // is the point — and closes once the edge commits the void.
  const voidBillReason = (reasonCodeId: string) => {
    if (options.billId() !== null) {
      options.voidWith(reasonCodeId, asks(), asks() ? options.approver.approval() : undefined);
    }
  };

  return { open, asks, ready, closeVoid, askVoidBill, voidBillReason };
}

/**
 * The open void, as a sheet over the pay screen (`../kit/Sheet.tsx`, migration step 3.3): the
 * manager's fields where asked, above the store's reasons in the pinned footer, and Cancel. A reason
 * calls `onSubmit` with its id, so the void stays at three taps; `data-step` marks the reasons for
 * the step gate. Escape and a tap on the scrim cancel, as Cancel does.
 */
export function VoidBillPanel(props: {
  state: ReturnType<typeof useVoidBill>;
  approver: Approver;
  onSubmit: (reasonCodeId: string) => void;
  /**
   * The void's refusal, from the screen's money act: said at the reasons, inside the sheet, since
   * nothing under a modal sheet can be read or dismissed (DS-23).
   */
  refusal: string | null;
  onDismiss: () => void;
  "data-step"?: string;
}) {
  return (
    <Sheet
      title={t("pay.void_title")}
      onCancel={() => props.state.closeVoid()}
      data-outcome="void-bill-sheet"
      footer={
        <>
          <p class="text-sm text-ink-muted">{t("pay.void_reason")}</p>
          <ReasonList
            class="mt-2"
            label={t("pay.void_reason")}
            reasons={reasonChoices(reasonsFor(VOID_BILL))}
            disabled={!props.state.ready()}
            data-step={props["data-step"]}
            onChange={(reason) => props.onSubmit(reason)}
          />
          <RefusalPanel message={props.refusal} onDismiss={props.onDismiss} />
          <Button class="mt-3 w-full" onClick={() => props.state.closeVoid()}>
            {t("common.cancel")}
          </Button>
        </>
      }
    >
      <Show when={props.state.asks()}>
        <p class="text-sm text-ink-muted">{t("pay.void_manager")}</p>
        <ApproverFields
          id="void-bill-approver"
          code={props.approver.code()}
          pin={props.approver.pin()}
          onCode={props.approver.setCode}
          onPin={props.approver.setPin}
          codeLabel={t("pay.approver_code")}
          pinLabel={t("pay.approver_pin")}
        />
      </Show>
    </Sheet>
  );
}
