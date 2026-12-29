// The order lines: a table's lines and the unsent ones, the words for their choices, sold-out
// items, modifier groups, courses, and the orders still live at boot (`GET /api/orders/live`).

import { createMemo, createRoot } from "solid-js";
import { produce } from "solid-js/store";
import { load } from "../engine";
import { recordAllGuests } from "../flows";
import { parseShares } from "../combo";
import { type ChoiceRow, choiceRows, parseChoices } from "../line-choices";
import { forgetLines } from "../closing";
import { walkInsOpenedSince, type LiveOrdersRead } from "../live-orders-read";
import type { CourseResponse } from "../../api/schemas";
import type { MenuItemResponse, ModifierGroup } from "../../api/schemas";
import { type OrderLine, PENDING, setState, state, type StoreShape } from "./core";
import { isString } from "./fold";

export function linesForTable(tableId: string): OrderLine[] {
  // A line added before the table's order was known waits under a provisional order of its own,
  // and is still this table's once the seat lands and the order is known, until the edge has it:
  // read by the order alone, it left the screen between the two, and payment with it.
  const ghost = `${PENDING}order:${tableId}`;
  const orderId = state.tableOrder[tableId] ?? ghost;
  return Object.values(state.lines).filter((line) => line.orderId === orderId || line.orderId === ghost);
}

// Drops the provisional line the edge's event confirms: the same item, choices and note, added on
// this device to the same order (or before its order was known), oldest first.
export function confirmProvisional(draft: StoreShape, line: OrderLine): void {
  const ghost = Object.values(draft.lines).find(
    (held) =>
      held.orderLineId.startsWith(PENDING) &&
      held.menuItemId === line.menuItemId &&
      (held.orderId === line.orderId || held.orderId.startsWith(PENDING)) &&
      held.note === line.note &&
      held.modifierMenuItemIds.join() === line.modifierMenuItemIds.join(),
  );
  if (ghost !== undefined) {
    delete draft.lines[ghost.orderLineId];
  }
}

// The lines on this table that the kitchen has not been told about yet — what one tap on Send acts
// on, and the number the button carries. `docs/ui-ux.md` §3 has asked for that count since P6.
export function unfiredLinesForTable(tableId: string): OrderLine[] {
  // Not a line still sending: the edge has nothing to fire for it yet.
  return linesForTable(tableId).filter(
    (line) => line.state === "ORDER_LINE_STATE_ADDED" && line.pending !== true,
  );
}

/** Whether a line had a guest note the edge no longer holds — it restarted since (ADR-0157). */
export function noteLost(line: OrderLine): boolean {
  return line.notePresent === true && line.note === undefined;
}

// The words for a line's chosen modifiers, in the order they were added.
//
// Resolved against the **live** price book, not a snapshot, and that is the right way round here: an
// order screen and a kitchen board show an open order, so they want today's spelling — the same rule
// `CounterOrderLine` and the edge's own `ticket_line` follow. A receipt is the other case and takes
// the name captured at add time (ADR-0129), because a settled bill must not change.
//
// An id the menu does not name falls back to the id rather than to a blank, exactly as the kitchen
// ticket does: a cook can still match it to a screen, and a silently empty modifier is how the wrong
// dish gets made.
export function modifierNames(line: OrderLine): string[] {
  return line.modifierMenuItemIds.map((id) => named().get(id) ?? id);
}

// Every dish's name by its id, and every option group, from the store's own price book and then the
// counter's (the first to name an id wins). Built once per price book: the order screen and the
// pass ask for each choice of each line, and used to walk the whole menu every time.
const { named, groups } = createRoot(() => ({
  named: createMemo(() => {
    const names = new Map<string, string>();
    for (const item of [state.menu, ...Object.values(state.walkInMenu)].flat()) {
      if (!names.has(item.menu_item_id)) {
        names.set(item.menu_item_id, item.display_name);
      }
    }
    return names;
  }),
  groups: createMemo(() => [...state.modifierGroups, ...Object.values(state.walkInModifierGroups).flat()]),
}));

// The rows a line's options read as, nested and with halves and kitchen notes marked
// (`./line-choices`), against the live price book and the published groups.
export function lineChoiceRows(line: OrderLine): ChoiceRow[] {
  return choiceRowsOf(line.modifierChoices, line.modifierMenuItemIds);
}

// The same rows for a line that is no `OrderLine`: one on a guest order waiting for staff.
export function choiceRowsOf(choices: OrderLine["modifierChoices"], flatIds: readonly string[]): ChoiceRow[] {
  return choiceRows(choices, flatIds, (id) => named().get(id), groups());
}

// Marks an item sold out, or back, in the price book this device holds.
export function setSoldOut(menuItemId: string, soldOut: boolean): void {
  const index = state.menu.findIndex((item) => item.menu_item_id === menuItemId);
  if (index >= 0) {
    setState("menu", index, { sold_out: soldOut, available: !soldOut });
  }
  // A mark is the store's, whatever channel the dish sells on: the counter's books follow it.
  for (const [channel, book] of Object.entries(state.walkInMenu)) {
    const walkIn = book.findIndex((item) => item.menu_item_id === menuItemId);
    if (walkIn >= 0) {
      setState("walkInMenu", channel, walkIn, { sold_out: soldOut, available: !soldOut });
    }
  }
}

/// The groups this item attaches, in the order it names them (ADR-0127).
///
/// A group the item names and the store has not published is skipped rather than blocking the sale,
/// the same way the compiled book's own `groups_for` skips it: a partial publish is a real state,
/// and a till that stopped selling a pizza over a late-arriving "extra cheese" would be worse than
/// one that asks a question fewer.
export function groupsFor(
  item: MenuItemResponse,
  groups: readonly ModifierGroup[] = state.modifierGroups,
): ModifierGroup[] {
  return item.modifier_group_ids
    .map((id) => groups.find((group) => group.modifier_group_id === id))
    .filter((group): group is ModifierGroup => group !== undefined);
}

/// Whether `chosen` satisfies every group this item attaches — the same arithmetic the edge runs,
/// so the till refuses before the round trip rather than after it. The edge is still the authority:
/// this exists to keep a refusal off the screen, not to replace the check.
export function modifiersSatisfied(
  item: MenuItemResponse,
  chosen: string[],
  groups: readonly ModifierGroup[] = state.modifierGroups,
): boolean {
  return groupsFor(item, groups).every((group) => {
    const count = chosen.filter((id) => group.member_menu_item_ids.includes(id)).length;
    return count >= group.min_select && count <= group.max_select;
  });
}

// The courses this table still has unsent food on, in the store's service order (ADR-0130).
//
// Only the courses with something to send: a "Send desserts" button on a table whose desserts have
// all gone is a control that does nothing, and the operator learns to distrust the row. The order is
// the compiler's, taken as given — `state.courses` arrives sorted, and sorting it again here would
// be a second place deciding the service sequence.
//
// Empty on a store with courses off, so the row simply is not drawn: the edge refuses a
// fire-by-course there, and offering one would be an act it will not honour.
export function unsentCoursesForTable(tableId: string): CourseResponse[] {
  if (!state.coursesEnabled) {
    return [];
  }
  const waiting = new Set(
    unfiredLinesForTable(tableId)
      .map((line) => line.courseId)
      .filter(isString),
  );
  return state.courses.filter((course) => waiting.has(course.course_id));
}

// What the store is in the middle of: every open order, its lines, and the bill already on it.
//
// The other loaders describe what the store *sells*. None of them describes what it is *doing*, and
// a device learns that from the fan-out — which carries what happens next, never what already
// happened. So a till that reloaded, a tablet that woke from sleep and a kitchen display switched on
// mid-service each drew an empty order over live food: `linesForTable` had no order for the table,
// and `firedLines` had no lines at all. This is the read that gives a device back what it missed.
//
// It **merges** rather than replaces. Events can land while the request is in flight, and the fold
// is the authority on anything newer than this snapshot; replacing wholesale would drop a line added
// a moment ago. Read through the engine (`./registry`): a failed read leaves what we hold.
export function loadLiveOrders(): Promise<void> {
  return load("live_orders");
}

// Writes a line the live read or its added event answers, into the object already held for it when
// there is one. The
// order screen lists lines by object, so a read that put a new object in place of every line rebuilt
// every row, and closed whatever a row had open (a reprice keypad mid-entry, found in CI once the
// debug edge answered faster). Fields the read does not carry are dropped, as a replacement did.
export function keepLine(draft: StoreShape, next: OrderLine): void {
  const held = draft.lines[next.orderLineId];
  if (held === undefined) {
    draft.lines[next.orderLineId] = next;
    return;
  }
  const fields = held as unknown as Record<string, unknown>;
  for (const field of Object.keys(fields)) {
    if (!(field in next)) delete fields[field];
  }
  Object.assign(held, next);
}

// Applies the live orders read (`./live-orders-read`).
export function applyLiveOrders(read: LiveOrdersRead): void {
  const { orders, kitchen } = read;
  const live = new Set(orders.map((order) => order.order_id));
  const opened = walkInsOpenedSince(read).flatMap((orderId) => {
    const channel = state.walkInChannels[orderId];
    return channel === undefined ? [] : [[orderId, channel] as const];
  });
  const waiting = (kitchen ?? []).filter((order) => !live.has(order.order_id));
  setState(
    produce((draft) => {
      // The answer is the whole live set, so it replaces the one held rather than merging into it:
      // an order this device thought open and the edge no longer lists has been settled.
      draft.liveOrders = Object.fromEntries(orders.map((order) => [order.order_id, true]));
      // The channel of each walk-in the edge names one for, replacing the set held for the same
      // reason: a walk-in that is no longer live needs no book. One opened since the read began
      // keeps the guest's answer the till holds.
      draft.walkInChannels = Object.fromEntries([
        ...orders.flatMap((order) =>
          order.table_id === undefined && order.sales_channel !== undefined
            ? [[order.order_id, order.sales_channel] as const]
            : [],
        ),
        ...opened,
      ]);
      // The same for the kitchen's own set, when the edge answered: a paid order it no longer
      // lists has been bumped, or its day has ended.
      if (kitchen !== null) {
        draft.kitchenOrders = Object.fromEntries(waiting.map((order) => [order.order_id, true]));
      }
      draft.toldReady = Object.fromEntries(
        [...orders, ...waiting].flatMap((order) => (order.told_ready === true ? [[order.order_id, true]] : [])),
      );
      for (const order of [...orders, ...waiting]) {
        // Every part still open on a split table, or on an edge older than that list, the one bill
        // it names.
        const open =
          order.open_bill_ids ?? (order.bill_id !== undefined ? [order.bill_id] : []);
        for (const id of open) {
          draft.billOrder[id] = order.order_id;
        }
        if (order.table_id !== undefined) {
          draft.tableOrder[order.table_id] = order.order_id;
          draft.orderTable[order.order_id] = order.table_id;
          if (open.length > 0) {
            draft.openBills[order.table_id] = [...open];
          }
        }
        for (const line of order.lines) {
          keepLine(draft, {
            orderLineId: line.order_line_id,
            orderId: order.order_id,
            name: line.display_name,
            quantityMilli: line.quantity.milli,
            lineTotal: line.line_total,
            state: line.state,
            // `?? []` for an edge that predates the field, not for one that sends an empty list:
            // both mean the line carries no modifiers, and the till draws the same row either way.
            modifierMenuItemIds: line.modifier_menu_item_ids ?? [],
            modifierChoices: parseChoices(line.modifier_choices),
            // `?? undefined` for an edge older than either field: the line then reads as before.
            menuItemId: line.menu_item_id ?? undefined,
            componentShares: parseShares(line.component_shares),
            seat: line.seat,
            // `?? undefined` because the wire omits it rather than sending null, and an absent
            // course is a line on none — the state every line is in until a store authors one.
            courseId: line.course_id ?? undefined,
            // `?? undefined` for an edge that predates the field as much as for a line not yet
            // fired: both mean the board has no age to show, and it draws the same row either way.
            firedTime: line.fired_time ?? undefined,
            stationId: line.station_id ?? undefined,
            notePresent: line.note_present ?? false,
            note: line.note ?? undefined,
          });
          if (line.bumped) {
            draft.bumped[line.order_line_id] = line.bumped_time ?? "";
          } else if (draft.bumped[line.order_line_id] !== "") {
            // Brought back while this device was not listening. A bump of its own still on the way
            // stays painted.
            delete draft.bumped[line.order_line_id];
          }
        }
      }
      // The read is the whole live set, so an order it does not list, the kitchen is not still
      // making, and no table or walk-in opened since the read began holds, has ended: its lines go.
      const kept = new Set([
        ...live,
        ...Object.keys(draft.kitchenOrders),
        ...Object.values(draft.tableOrder),
        ...opened.map(([orderId]) => orderId),
      ]);
      for (const line of Object.values(draft.lines)) {
        if (!kept.has(line.orderId) && !line.orderId.startsWith(PENDING)) {
          forgetLines(draft, line.orderId);
        }
      }
    }),
  );
  // Each table's guest count as the edge holds it, so a till that reloads knows what one that heard
  // the seat knows (`./flows.ts`): omitted, the table was seated without one, as on the live link.
  recordAllGuests(
    orders.flatMap((order) =>
      order.table_id === undefined ? [] : [[order.table_id, order.guest_count ?? undefined] as const],
    ),
  );
}
