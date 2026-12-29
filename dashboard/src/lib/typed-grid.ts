// A grid of texts typed over what was read and saved whole, such as the tax rates and the
// translations.
//
// Reading one again used to put the server's grid in place of everything typed, which after
// somebody else's save threw away a page of work. Now each cell is weighed on its own: one nobody
// typed in follows what is saved, one that was typed in keeps what was typed, and where both changed
// it the other person's text is remembered, so the screen can show it beside the cell.

import { createSignal, untrack } from "solid-js";

import { useUnsaved } from "./unsaved";

/** Row, then column, to the text in the cell. A cell that is not there reads as empty. */
export type Grid = Readonly<Record<string, Readonly<Record<string, string>>>>;

const at = (grid: Grid, row: string, column: string) => grid[row]?.[column] ?? "";

/** The keys of two records, each once. */
const keys = (a: object | undefined, b: object | undefined) => [...new Set([...Object.keys(a ?? {}), ...Object.keys(b ?? {})])];

/** What was typed over `base`, laid over `now`; and the text in `now` of each cell both changed. */
export function mergeGrid(typed: Grid, base: Grid, now: Grid): { cells: Grid; theirs: Grid } {
  const cells: Record<string, Record<string, string>> = {};
  const theirs: Record<string, Record<string, string>> = {};
  for (const row of keys(now, typed)) {
    const kept = keys(now[row], typed[row]).filter((column) => at(typed, row, column) !== at(base, row, column));
    // A row somebody removed goes, unless something was typed in it; a row added here stays.
    if (now[row] === undefined && kept.length === 0 && base[row] !== undefined) {
      continue;
    }
    cells[row] = { ...now[row] };
    for (const column of kept) {
      const mine = at(typed, row, column);
      const other = at(now, row, column);
      cells[row][column] = mine;
      if (other !== at(base, row, column) && other !== mine) {
        (theirs[row] ??= {})[column] = other;
      }
    }
  }
  return { cells, theirs };
}

/** The cells that hold something, in order: an emptied cell and one never filled are the same. */
const filled = (grid: Grid) =>
  Object.keys(grid)
    .sort()
    .flatMap((row) => Object.keys(grid[row] ?? {}).sort().map((column) => [row, column, at(grid, row, column)]))
    .filter(([, , text]) => text !== "");

/** A grid being typed in. */
export function createTypedGrid() {
  const [cells, setCells] = createSignal<Grid>({});
  const [theirs, setTheirs] = createSignal<Grid>({});
  // What the cells are typed over, and whose it is: another tenant's typing is not this one's.
  let base: Grid = {};
  useUnsaved(() => JSON.stringify(filled(cells())) !== JSON.stringify(filled(base)));
  let owner = "";
  return {
    cells,
    row: (row: string) => cells()[row] ?? {},
    set: (row: string, column: string, text: string) => setCells({ ...cells(), [row]: { ...cells()[row], [column]: text } }),
    /** Adds an empty row. */
    add: (row: string) => setCells({ ...cells(), [row]: {} }),
    /** What somebody else saved in a cell that was typed in here too, while the two differ. */
    theirs: (row: string, column: string): string | undefined => {
      const other = theirs()[row]?.[column];
      return other === at(cells(), row, column) ? undefined : other;
    },
    /** The grid as it was just read for `tenant`. Untracked: typing must not read the grid again. */
    read: (now: Grid, tenant: string) => {
      const merged = tenant === owner ? mergeGrid(untrack(cells), base, now) : { cells: now, theirs: {} };
      owner = tenant;
      base = now;
      setCells(merged.cells);
      setTheirs(merged.theirs);
    },
    /** `sent` is saved: only what was typed since is laid over the next read. */
    saved: (sent: Grid) => {
      base = sent;
    },
  };
}
