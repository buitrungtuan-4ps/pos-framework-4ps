// Identifier columns, folded away (UX Phase 1, ux-hq #26).
//
// Nearly every table in the console carried a "Technical details" column — Stores, People, Floor,
// Devices, Inventory… — so an owner's table read as half identifiers, each behind its own little
// disclosure. A column built here is `technical`: `DataTable` leaves it out until the table's own
// "Show technical details" is pressed, and then shows the identifiers plainly, ready to copy.

import { createSignal, type JSX, Show } from "solid-js";

import { t } from "../i18n";
import type { Column } from "./kit";

/** A column of `id(row)`, shown only on request. `header` defaults to "Technical details". */
export function technicalColumn<T>(id: (row: T) => JSX.Element, header?: string): Column<T> {
  return {
    key: "id",
    header: header ?? t("common.technicalDetails"),
    technical: true,
    cell: (row) => <span class="break-all font-mono text-xs text-ink-muted">{id(row)}</span>,
  };
}

/** A table's technical columns: the ones to draw now, and the button that shows or hides them. */
export function useTechnicalColumns<T>(columns: () => readonly Column<T>[]) {
  const [shown, setShown] = createSignal(false);
  const Toggle = () => (
    <Show when={columns().some((column) => column.technical)}>
      <button
        type="button"
        aria-pressed={shown()}
        class="min-h-6 self-start text-xs text-ink-muted underline transition-colors hover:text-ink"
        onClick={() => setShown((now) => !now)}
      >
        {shown() ? t("table.hideTechnical") : t("table.showTechnical")}
      </button>
    </Show>
  );
  return { columns: () => columns().filter((column) => !column.technical || shown()), Toggle };
}
