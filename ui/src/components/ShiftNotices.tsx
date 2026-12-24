// The notices above the cash shift's cards: what the store is waiting for, a device that is no till,
// whose drawer this is, and a shift still open after its business day ended (ADR-0167). Each is a
// sentence and no act, so the screen's cards stay the only place anything is done.

import { Show } from "solid-js";

import { t } from "../i18n";

/** What the shift screen knows that the notices say. */
export interface ShiftNoticeFacts {
  /** The drawer model the store has published while an open drawer keeps the other (decision 8). */
  readonly waiting?: string | undefined;
  /** Whether this device is no till where the store keeps a drawer per till (decision 6). */
  readonly noTill: boolean;
  /** This till's own drawer's name, where it has one. */
  readonly ownName?: string | undefined;
  /** Whether the shift is still open once its business day has ended (decision 11). */
  readonly dayEnded: boolean;
}

const NOTICE = "mb-3 rounded-token border border-awaiting px-3 py-2 text-ink";

export function ShiftNotices(props: ShiftNoticeFacts) {
  return (
    <>
      {/* Worded for each way, since a store may change either way and waits all the same. */}
      <Show when={props.waiting}>
        {(model) => (
          <p class={NOTICE} role="status" data-outcome="model-waiting">
            {t(model() === "DRAWER_MODEL_PER_TERMINAL" ? "shift.waiting_per_till" : "shift.waiting_per_store")}
          </p>
        )}
      </Show>
      <Show when={props.noTill}>
        <p class={NOTICE} role="status" data-outcome="no-till">
          {t("shift.not_a_till")}
        </p>
      </Show>
      <Show when={props.ownName}>
        {(name) => (
          <h2 class="mb-3 font-semibold" data-outcome="own-drawer">
            {t("shift.own_drawer", { name: name() })}
          </h2>
        )}
      </Show>
      <Show when={props.dayEnded}>
        <p class={NOTICE} role="status" data-outcome="day-ended">
          {t("shift.day_ended")}
        </p>
      </Show>
    </>
  );
}
