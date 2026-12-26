// The order screen's menu heading (`../screens/Order.tsx`): the mode that marks dishes sold out
// (86), and why the menu sells nothing while a bill is open.
//
// Marking is a mode rather than a control on every button, so a tap meant to sell during a rush can
// never take a dish off the menu by accident.

import { Show } from "solid-js";

import { t } from "../i18n";
import { can } from "../state/permissions";

export function MenuToolbar(props: {
  /** Whether a tap on a dish marks it rather than sells it. */
  readonly marking: boolean;
  /** Whether a bill is open on the order. */
  readonly billed: boolean;
  readonly startMarking: () => void;
  readonly stopMarking: () => void;
}) {
  return (
    <>
      <div class="mb-2 flex items-center justify-between gap-2">
        <h2 class="text-sm font-semibold text-ink-muted">{t("order.menu")}</h2>
        <Show
          when={props.marking}
          fallback={
            <Show when={can("sales.item.mark_unavailable")}>
            <button
              type="button"
              class="min-h-touch rounded-token border border-line px-3 text-sm text-ink-muted"
              data-step="startMarking"
              onClick={() => props.startMarking()}
            >
              {t("order.mark_sold_out")}
            </button>
            </Show>
          }
        >
          <button
            type="button"
            class="min-h-touch rounded-token border border-line px-3 text-sm font-semibold"
            onClick={() => props.stopMarking()}
          >
            {t("order.mark_sold_out_done")}
          </button>
        </Show>
      </div>
      <Show when={props.marking}>
        <p class="mb-3 text-sm text-ink-muted" role="status">
          {t("order.mark_sold_out_hint")}
        </p>
      </Show>
      {/* The bill is open, so the menu sells nothing: said here, where the tap would have gone,
          with the way to order more. Marking a dish sold out has nothing to do with the bill and
          stays available. */}
      <Show when={props.billed && !props.marking}>
        <p
          class="mb-3 rounded-token border border-line bg-surface px-3 py-2 text-sm"
          role="status"
          data-outcome="bill-open-locked"
        >
          {t("order.bill_open_locked")}
        </p>
      </Show>
    </>
  );
}
