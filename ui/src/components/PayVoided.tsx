// What the pay screen becomes once the bill is voided here (`../screens/Pay.tsx`): no money was
// taken, and the order is still sitting on the table to be charged again. The way back is the order,
// not the floor — a voided bill usually means the cashier is about to open the right one.

import { useNavigate } from "@solidjs/router";

import { t } from "../i18n";
import { takeFocus } from "../lib/take-focus";

export function PayVoided(props: {
  /** What voiding a part-paid bill gave back (ADR-0220 decision 4), or null where nothing was paid. */
  readonly givenBack: string | null;
  readonly tableId: string;
}) {
  const navigate = useNavigate();
  return (
    <div ref={takeFocus} role="region" aria-labelledby="voided-title" class="mt-6 rounded-token border border-line bg-surface p-4" data-outcome="bill-voided">
      <p id="voided-title" class="text-lg font-semibold">{t("pay.void_done")}</p>
      <p class="mt-1 text-sm text-ink-muted" data-outcome={props.givenBack === null ? undefined : "void-gave-back"}>
        {props.givenBack ?? t("pay.void_done_hint")}
      </p>
      <button
        type="button"
        class="mt-4 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink"
        onClick={() => navigate(`/table/${props.tableId}`)}
      >
        {t("common.back_order")}
      </button>
    </div>
  );
}
