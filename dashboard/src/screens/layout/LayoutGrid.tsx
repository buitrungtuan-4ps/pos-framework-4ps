// The sale screen's grid for one channel, edited by dragging (UX Phase 5, ux-hq #14).
//
// A button is moved by dragging it onto a cell, and a button not on the grid is dragged from the
// tray under it; dropping on a cell another button holds swaps the two. Dragging is not the only
// way: a focused button moves one cell with the arrow keys, and Delete takes it off the grid into
// the tray (`moveBy`), so the grid works from a keyboard and a screen reader. Each move is one
// conditional write per button through the page's own `onMove`, so a layout someone else edited
// since it was read is refused, not overwritten.
//
// No customer or employee identifier passes through here: item names and grid cells.

import { createMemo, createSignal, For, type JSX, Show } from "solid-js";

import type { LayoutButton } from "../../api/schemas";
import { t } from "../../i18n";

/** The most columns and rows the grid draws, whatever a stray position says. */
export const MAX_GRID = 20;
/** The fewest columns the grid draws, so an empty channel still has somewhere to drop. */
const MIN_COLUMNS = 4;

/** Where a button goes: a cell, or `null` for off the grid. */
export type Cell = { column: number; row: number } | null;

const cellKey = (column: number, row: number) => `${column},${row}`;

/** The cell an arrow key moves a button at `from` to, or `undefined` for any other key. */
export function moveBy(from: { column: number; row: number }, key: string): Cell | undefined {
  const step: Record<string, [number, number]> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
  };
  if (key === "Delete" || key === "Backspace") {
    return null;
  }
  const delta = step[key];
  if (!delta) {
    return undefined;
  }
  const column = Math.min(MAX_GRID - 1, Math.max(0, from.column + delta[0]));
  const row = Math.min(MAX_GRID - 1, Math.max(0, from.row + delta[1]));
  return { column, row };
}

export function LayoutGrid(props: {
  /** The channel's buttons, in sort order. */
  buttons: readonly LayoutButton[];
  busy: boolean;
  onEdit: (button: LayoutButton) => void;
  /** Puts `button` at `to`, swapping with `displaced` when the cell was held. */
  onMove: (button: LayoutButton, to: Cell, displaced: LayoutButton | null) => void;
}) {
  const [dragged, setDragged] = createSignal<string | null>(null);
  const positioned = createMemo(() => props.buttons.filter((button) => button.position));
  const tray = createMemo(() => props.buttons.filter((button) => !button.position));
  const at = createMemo(() => occupancy(positioned()));
  const extent = createMemo(() => extentOf(positioned()));
  const cells = createMemo(() =>
    Array.from({ length: extent().rows * extent().columns }, (_, index) => ({
      column: index % extent().columns,
      row: Math.floor(index / extent().columns),
    })),
  );
  const holder = (to: Cell) =>
    to === null ? null : (at().get(cellKey(to.column, to.row))?.[0] ?? null);
  const byId = (id: string | null) => props.buttons.find((button) => button.menu_item_id === id);

  const drop = (to: Cell) => {
    const button = byId(dragged());
    setDragged(null);
    if (!button || props.busy) {
      return;
    }
    if (!sameCell(button.position, to)) {
      props.onMove(button, to, holder(to));
    }
  };

  const onKey = (button: LayoutButton, event: KeyboardEvent) => {
    if (!button.position || props.busy) {
      return;
    }
    const to = moveBy(button.position, event.key);
    if (to === undefined) {
      return;
    }
    event.preventDefault();
    const held = holder(to);
    props.onMove(button, to, held === button ? null : held);
  };

  const chip = (button: LayoutButton, onGrid: boolean) => (
    <Chip
      button={button}
      onGrid={onGrid}
      busy={props.busy}
      onDragStart={() => setDragged(button.menu_item_id)}
      onDragEnd={() => setDragged(null)}
      onKey={(event) => onKey(button, event)}
      onEdit={() => props.onEdit(button)}
    />
  );

  return (
    <div class="flex flex-col gap-3">
      <p class="text-sm text-ink-muted">{t("layout.dragHint")}</p>
      <div class="w-fit max-w-full overflow-x-auto rounded-token border-4 border-line bg-surface-raised p-3">
        <div
          class="grid gap-2"
          style={{ "grid-template-columns": `repeat(${extent().columns}, minmax(5rem, 1fr))` }}
        >
          <For each={cells()}>
            {(cell) => {
              const here = () => at().get(cellKey(cell.column, cell.row)) ?? [];
              return (
                <div
                  data-cell={cellKey(cell.column, cell.row)}
                  class={`flex min-h-touch flex-col gap-1 rounded-token border p-1 ${
                    here().length > 1
                      ? "border-danger"
                      : here().length === 1
                        ? "border-accent"
                        : "border-dashed border-line"
                  }`}
                  onDragOver={(event) => event.preventDefault()}
                  onDrop={(event) => {
                    event.preventDefault();
                    drop(cell);
                  }}
                >
                  <For each={here()}>{(button) => chip(button, true)}</For>
                </div>
              );
            }}
          </For>
        </div>
      </div>
      <Tray
        buttons={tray()}
        busy={props.busy}
        chip={(button) => chip(button, false)}
        onDrop={() => drop(null)}
        onPlace={(button) => props.onMove(button, firstFree(at(), extent().columns), null)}
      />
    </div>
  );
}

/** Whether a button at `from` dropped on `to` stays where it is. */
function sameCell(from: Cell, to: Cell): boolean {
  return to === null ? from === null : from?.column === to.column && from?.row === to.row;
}

/** Which buttons sit in each cell, by `column,row`: usually one, more on a collision. */
function occupancy(positioned: readonly LayoutButton[]): Map<string, LayoutButton[]> {
  const map = new Map<string, LayoutButton[]>();
  for (const button of positioned) {
    if (button.position) {
      const cell = cellKey(button.position.column, button.position.row);
      map.set(cell, [...(map.get(cell) ?? []), button]);
    }
  }
  return map;
}

/** The grid drawn: one spare column and row beyond the furthest button, so there is room to drop. */
function extentOf(positioned: readonly LayoutButton[]): { columns: number; rows: number } {
  let columns = MIN_COLUMNS;
  let rows = 1;
  for (const button of positioned) {
    if (button.position) {
      columns = Math.max(columns, button.position.column + 2);
      rows = Math.max(rows, button.position.row + 2);
    }
  }
  return { columns: Math.min(MAX_GRID, columns), rows: Math.min(MAX_GRID, rows) };
}

/** The first empty cell, row by row, for a button placed from the keyboard. */
export function firstFree(held: ReadonlyMap<string, unknown>, columns: number): Cell {
  for (let index = 0; index < MAX_GRID * MAX_GRID; index += 1) {
    const column = index % columns;
    const row = Math.floor(index / columns);
    if (!held.has(cellKey(column, row))) {
      return { column, row };
    }
  }
  return null;
}

/** One button, on the grid or in the tray: dragged, moved by keys on the grid, opened by a click. */
function Chip(props: {
  button: LayoutButton;
  onGrid: boolean;
  busy: boolean;
  onDragStart: () => void;
  onDragEnd: () => void;
  onKey: (event: KeyboardEvent) => void;
  onEdit: () => void;
}) {
  return (
    <button
      type="button"
      draggable={!props.busy}
      disabled={props.busy}
      aria-label={
        props.onGrid
          ? t("layout.gridButtonLabel", {
              name: props.button.label,
              column: String((props.button.position?.column ?? 0) + 1),
              row: String((props.button.position?.row ?? 0) + 1),
            })
          : props.button.label
      }
      class="w-full cursor-grab rounded-token px-1 text-start text-sm text-ink hover:underline"
      onDragStart={(event) => {
        event.dataTransfer?.setData("text/plain", props.button.menu_item_id);
        props.onDragStart();
      }}
      onDragEnd={() => props.onDragEnd()}
      onKeyDown={(event) => props.onKey(event)}
      onClick={() => props.onEdit()}
    >
      {props.button.label}
    </button>
  );
}

/** The buttons not on the grid: a drop target that takes a button off it, and a way to place one. */
function Tray(props: {
  buttons: readonly LayoutButton[];
  busy: boolean;
  chip: (button: LayoutButton) => JSX.Element;
  onDrop: () => void;
  onPlace: (button: LayoutButton) => void;
}) {
  return (
    <div
      class="flex min-h-touch flex-col gap-1 rounded-token border border-dashed border-line p-2"
      onDragOver={(event) => event.preventDefault()}
      onDrop={(event) => {
        event.preventDefault();
        props.onDrop();
      }}
    >
      <span class="text-sm font-medium text-ink">{t("layout.tray")}</span>
      <Show
        when={props.buttons.length > 0}
        fallback={<span class="text-sm text-ink-muted">{t("layout.trayEmpty")}</span>}
      >
        <div class="flex flex-wrap gap-2">
          <For each={props.buttons}>
            {(button) => (
              <div class="flex items-center gap-1 rounded-token border border-line px-1">
                {props.chip(button)}
                <button
                  type="button"
                  disabled={props.busy}
                  class="min-h-touch px-2 text-sm text-accent underline"
                  onClick={() => props.onPlace(button)}
                >
                  {t("layout.placeOnGrid")}
                </button>
              </div>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}
