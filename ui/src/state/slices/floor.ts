// The floor: the store's tables and areas, each table's state, when its guests sat down, the seat
// a server rings for, and a party moved from one table to another.

import { produce } from "solid-js/store";
import { recordAllGuests } from "../flows";
import type { FloorResponse } from "../../api/schemas";
import { applyAreaPlaces } from "../floor-tree";
import {
  DEFAULT_LATE_AFTER_SECONDS,
  type FloorArea,
  setState,
  state,
  type StoreShape,
  type TableCard,
} from "./core";

// The floor the app draws — reactive, so a screen's `<For>` re-renders when `applyFloor` applies the
// store's real tables.
export function floorTables(): readonly TableCard[] {
  return state.floor;
}

// The floor grouped the way the store published it, areas in publication order.
//
// A plan with no areas — the fallback, or a store that never named one — comes back as a single
// unnamed group, so the screen has one shape to draw rather than two code paths.
export function floorAreas(): readonly FloorArea[] {
  const areas: FloorArea[] = [];
  for (const table of state.floor) {
    const last = areas.at(-1);
    if (last !== undefined && last.name === table.areaName) {
      last.tables.push(table);
    } else {
      areas.push({ name: table.areaName, tables: [table] });
    }
  }
  return areas;
}

// Whether this area was laid out on the floor editor's grid. Partial placement is treated as no
// placement: a grid with half its tables pinned and half falling back would put a table somewhere its
// position does not mean, which is worse than an honest list.
export function areaIsPlaced(area: FloorArea): boolean {
  return area.tables.length > 0 && area.tables.every((table) => table.position !== undefined);
}

// Reads the store's published floor plan and kitchen stations from the edge (ADR-0072) and folds them
// in: the real tables replace the default grid, and the plan's default station replaces the bootstrap
// fallback. Forgiving and never-blank — an empty plan or a failed read leaves the fallback in place,
// so the floor is never wiped out from under the operator.
export function applyFloor(response: FloorResponse): void {
  const tables: TableCard[] = [];
  for (const area of response.floor.areas ?? []) {
    for (const table of area.tables ?? []) {
      tables.push({
        id: table.table_id,
        label: table.label,
        state: state.tableState[table.table_id] ?? "TABLE_STATE_FREE",
        areaName: area.name,
        // Zero means "not recorded" on the wire, and that is what it stays here: the screen shows a
        // seat count only where the store gave one, rather than telling a host a table seats nobody.
        seats: table.seats ?? 0,
        position: table.position ? { column: table.position.column, row: table.position.row } : undefined,
      });
    }
  }
  const defaultStation = response.stations.default_station_id ?? undefined;
  setState(
    produce((draft) => {
      if (tables.length > 0) {
        draft.floor = tables;
        applyAreaPlaces(response.floor.areas);
        // Rebuild the table-state map for the synced tables, preserving any live state already folded
        // from the fan-out and defaulting new tables to free.
        // The edge's own view wins where it has one, because on the boot that matters this device
        // has folded nothing: the states reach a running till on the fan-out, and a till that was
        // not running when the guests sat down never saw those events. Before the edge sent them,
        // a reload drew every occupied table as free — on the home screen, so a server could seat a
        // table that already had people at it.
        //
        // Falling back to the state already folded, then to free, so an edge too old to send the
        // map leaves a running till exactly as it was rather than wiping it.
        const published = response.table_states ?? {};
        draft.tableState = Object.fromEntries(
          tables.map((table) => [
            table.id,
            published[table.id] ?? draft.tableState[table.id] ?? "TABLE_STATE_FREE",
          ]),
        );
        // When each seated table sat down, by the edge's reckoning, so a till that reloaded shows
        // the figure a till that watched does. An edge too old to send it leaves the times alone.
        if (response.seated_times !== undefined) {
          draft.seatedAt = { ...response.seated_times };
        }
      }
      if (defaultStation !== undefined) {
        draft.defaultStation = defaultStation;
      }
      draft.recallSeconds = response.recall_seconds;
      draft.stations = (response.stations.stations ?? []).map((station) => ({
        id: station.station_id,
        name: station.name,
        lateAfterSeconds: station.late_after_seconds ?? DEFAULT_LATE_AFTER_SECONDS,
      }));
    }),
  );  // Each seated table's guest count, or that it was seated without one (in `seated_times`, absent
  // from `guest_counts`): the live read lists only orders with lines, so a till that reloads or
  // resyncs over a table seated with nothing ordered learns its count here, as one that heard the
  // seat did (`./flows.ts`). An edge too old to send the counts leaves what the till knows.
  if (response.seated_times !== undefined && response.guest_counts !== undefined) {
    const counts = response.guest_counts;
    recordAllGuests(Object.keys(response.seated_times).map((table) => [table, counts[table]] as const));
  }
}

export function tableState(tableId: string): string {
  return state.tableState[tableId] ?? "TABLE_STATE_FREE";
}

// The guests at one table moved to another and took their order: the order, the time they sat down
// and the seat a server was ringing for go with them, and the table they left waits to be cleared —
// the same move the edge folds from `sales.table.transferred`. The states are the caller's: the edge's
// answer on this device, and what that answer always is on the fan-out.
export function moveOrder(
  draft: StoreShape,
  orderId: string,
  from: string,
  to: string,
  fromState: string,
  toState: string,
): void {
  if (draft.tableOrder[from] === orderId) {
    delete draft.tableOrder[from];
  }
  draft.tableOrder[to] = orderId;
  draft.orderTable[orderId] = to;
  draft.tableState[from] = fromState;
  draft.tableState[to] = toState;
  const seated = draft.seatedAt[from];
  if (seated !== undefined) {
    draft.seatedAt[to] = seated;
  }
  delete draft.seatedAt[from];
  const seat = draft.seatForTable[from];
  if (seat !== undefined) {
    draft.seatForTable[to] = seat;
  }
  delete draft.seatForTable[from];
}

// The floor label for a table id (the "3" of table 3), for the kitchen and expo tickets.
export function tableLabel(tableId: string): string {
  return state.floor.find((table) => table.id === tableId)?.label ?? tableId;
}

// Table counts by state, for the Today summary.
export function tableCounts(): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const table of state.floor) {
    const current = tableState(table.id);
    counts[current] = (counts[current] ?? 0) + 1;
  }
  return counts;
}

// When this table's guests sat down, or undefined for a table nobody is sitting at.
export function seatedAt(tableId: string): string | undefined {
  return state.seatedAt[tableId];
}

// Whether this store takes tips, as the edge reported it with the price book (roadmap-v3 **B1.3**).
//
// The domain half of B1.3 shipped first: `Payment.tip` reaches the edge, `decide_bill` requires
// `Capability::Tips`, and the settled event records the amount. None of it could ever fire, because
// the till had no tip entry at all — so `tip_amount` was zero on every payment a real store took.
// This is the gate that field is behind.
// Which seat the next items on this table go to, or `undefined` for the table itself.
export function seatFor(tableId: string): number | undefined {
  return state.seatForTable[tableId];
}

// Chooses the seat the next items go to. Tapping the seat already chosen clears it, so "back to the
// table" is the same control rather than a second one — and a server who has not decided whose dish
// it is can say so.
export function chooseSeat(tableId: string, seat: number): void {
  setState("seatForTable", tableId, state.seatForTable[tableId] === seat ? undefined! : seat);
}
