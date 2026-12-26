// The free tables a table's guests can move to (`../screens/Order.tsx`). A tap moves them, with
// their order, and opens the new table; the table they leave waits to be cleared. The list stays
// drawn, and hidden, while it is closed, so opening it builds nothing.

import { For, Show } from "solid-js";

import type { TableCard } from "../state/store";
import { t } from "../i18n";

export function MoveTablePanel(props: {
  /** Whether the list is open: asked for, and the table may move. */
  readonly open: boolean;
  /** The label of the table the guests leave. */
  readonly label: string;
  /** The last move's refusal, shown in the list rather than under a bill it may be drawn over. */
  readonly error: string | null;
  readonly freeTables: readonly TableCard[];
  readonly onCancel: () => void;
  readonly moveTo: (tableId: string) => void;
}) {
  return (
    <div hidden={!props.open}>
      <div class="mb-3 rounded-token border border-line bg-surface p-3">
        <div class="mb-1 flex items-center justify-between gap-2">
          <h2 class="font-semibold">{t("order.move_title", { label: props.label })}</h2>
          <button
            type="button"
            class="min-h-touch rounded-token border border-line px-3 text-sm"
            onClick={() => props.onCancel()}
          >
            {t("common.cancel")}
          </button>
        </div>
        <p class="mb-2 text-sm text-ink-muted">{t("order.move_hint")}</p>
        <Show when={props.error}>
          {(message) => (
            <p class="mb-2 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
              {message()}
            </p>
          )}
        </Show>
        <Show
          when={props.freeTables.length > 0}
          fallback={<p class="text-sm text-ink-muted">{t("order.move_none_free")}</p>}
        >
          <div class="grid grid-cols-3 gap-2 tablet:grid-cols-6 terminal:grid-cols-4">
            <For each={props.freeTables}>
              {(table) => (
                <button
                  type="button"
                  class="min-h-touch rounded-token border border-line px-2 py-2 font-semibold"
                  data-step="moveTo"
                  onClick={() => void props.moveTo(table.id)}
                >
                  {t("common.table", { label: table.label })}
                </button>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}
