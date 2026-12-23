// A line's options as rows (`../state/line-choices`): each indented under the choice it was made
// for, halves as "½", more than one as "×2", and a preset note marked as the kitchen's. The order
// screen and the kitchen board draw the same rows.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import type { ChoiceRow } from "../state/line-choices";

/** The rows, under the item. `struck` strikes them through with a voided line. */
export function ChoiceList(props: { rows: readonly ChoiceRow[]; struck?: boolean; size?: string }) {
  return (
    <span class={`block text-ink-muted ${props.size ?? "text-sm"}`} classList={{ "line-through": props.struck === true }}>
      <For each={props.rows}>
        {(row) => (
          <span class="block" style={{ "padding-inline-start": `${(row.depth - 1) * 1}rem` }} data-choice-depth={row.depth}>
            {row.depth > 1 ? "› " : ""}
            {row.text}
            <Show when={row.kitchenOnly}>
              <span class="ms-1 text-xs" data-outcome="choice-kitchen-only">
                {t("order.choice_kitchen_only")}
              </span>
            </Show>
          </span>
        )}
      </For>
    </span>
  );
}

/** The rows on a kitchen ticket: one size up, "+" before an option of the dish, "›" deeper. */
export function TicketChoices(props: { rows: readonly ChoiceRow[] }) {
  return (
    <ul class="text-base text-ink-muted" data-outcome="ticket-modifiers">
      <For each={props.rows}>
        {(row) => (
          <li style={{ "padding-inline-start": `${(row.depth - 1) * 1.25}rem` }} data-choice-depth={row.depth}>
            {row.depth > 1 ? "› " : "+ "}
            {row.text}
            <Show when={row.kitchenOnly}>
              <span class="ms-1 text-sm" data-outcome="choice-kitchen-only">
                {t("order.choice_kitchen_only")}
              </span>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}
