// What four edge writes paint and undo: adding a line (with its modifiers and note), changing a
// quantity, moving a table, and seating a free one (ADR-0188). This was once the list of the only
// acts the till painted first (ADR-0173 decision 4). That list is retired: since ADR-0196 every act
// the catalogue marks an edge write paints first, on the one path in `./edge-write`, and a unit test
// (`unit/edge-write-coverage.test.ts`) holds every such act to it. These four keep their paint here
// because a line that is sending is drawn apart from the edge's lines.
//
// - **The screen moves at once.** The line, the quantity or the table changes on the tap, marked as
//   sending, and one request goes to the edge. Nothing is queued: the edge is the only writer, and a
//   write it did not answer fails now (ADR-0173 decision 5).
// - **No amount is the device's.** A line that is sending shows no figure; the line's own amount
//   comes with the edge's event, and the bill's totals are always the edge's check. Payment waits,
//   and says why, while any write is in flight or any line is still sending.
// - **The edge decides.** Its event, or its answer, whichever lands first, confirms the change. A
//   refusal rolls it back and the screen shows the refusal's own sentence. A write with no answer
//   rolls back and the open orders are read again, because the edge may have made it.

import { takeTypedPrice } from "./sell";
import { createSignal } from "solid-js";

import { api } from "../api/client";
import type { LineRequest, MenuItemResponse, OrderLineRequest } from "../api/schemas";
import { type Money, addMoney } from "../lib/money";
import { type Choice, flatModifiers, type MenuView, unitPriceWith, wireChoices } from "./options";
import { errorMessage } from "../lib/errors";
import { editWrite } from "./edge-write";
import { forgetGuests, learnMissingGuests, recordGuests, seatSteps, tableFacts } from "./flows";
import { hasReactions, react } from "./reactions";
import { load } from "./engine";
import { PENDING, type OrderLine, linesForTable, loadLiveOrders, moveOrder, state, updateStore, walkInOrder } from "./store";
import { repeatOf, type Wanted } from "./repeat-tap";


// How long a write the edge answered waits for its event before the open orders are read again.
const EVENT_WAIT_MS = 1_500;

let provisionalCount = 0;

/** What every write on an order reads again when the edge did not answer. */
const rereadOrders = () => void loadLiveOrders();

// The edge answered: if its event has not brought the line's own figures by now, read them.
function awaitEvent(lineId: string): void {
  setTimeout(() => {
    if (state.lines[lineId]?.pending === true) {
      void loadLiveOrders();
    }
  }, EVENT_WAIT_MS);
}

// ---- seating a free table at once (ADR-0188) ----------------------------------------------------
//
// The tap marks the table as seating and the Order screen opens at once; lines added there are
// provisional and wait for the seat before they are sent. The edge's answer confirms it, and payment
// waits for that answer as for any write in flight. A refusal (another till seated it first:
// `BILL_ALREADY_OPEN`) takes the server back to the floor with the refusal's sentence, and the lines
// typed meanwhile are kept in a note there rather than lost. No answer reads the floor and the open
// orders again, because the edge may have seated it.

const seats = new Map<string, Promise<boolean>>();
const [seatingTables, setSeatingTables] = createSignal<ReadonlySet<string>>(new Set());
const [seatRefusal, setSeatRefusal] = createSignal<{ message: string; lines: string[] } | null>(null);

export { seatRefusal, setSeatRefusal };

// Whether the till is waiting for the edge to seat this table.
export function seating(tableId: string): boolean {
  return seatingTables().has(tableId);
}

function settled(tableId: string): void {
  seats.delete(tableId);
  setSeatingTables((tables) => new Set([...tables].filter((table) => table !== tableId)));
}

// Seats a free table at once; `refused` runs, after the rollback, when the edge says no.
export function seatAtOnce(tableId: string, refused: () => void, guestCount?: number): void {
  const was = state.tableState[tableId];
  const seat = editWrite("sales.table.seat", {
    paint: () => {
      updateStore((draft) => {
        draft.tableState[tableId] = "TABLE_STATE_OCCUPIED";
        draft.seatedAt[tableId] ??= new Date().toISOString();
      });
      setSeatingTables((tables) => new Set([...tables, tableId]));
      setSeatRefusal(null);
      recordGuests(tableId, guestCount);
      return (caught) => {
        forgetGuests(tableId);
        const ghost = `${PENDING}order:${tableId}`;
        const kept = Object.values(state.lines).filter((line) => line.orderId === ghost);
        updateStore((draft) => {
          for (const line of kept) {
            delete draft.lines[line.orderLineId];
          }
          draft.tableState[tableId] = was ?? "TABLE_STATE_FREE";
          delete draft.seatedAt[tableId];
        });
        settled(tableId);
        setSeatRefusal({ message: errorMessage(caught), lines: kept.map((line) => line.name) });
        // The edge may have seated it, or another till may have: read the room again either way.
        void load("floor", true);
      };
    },
    send: () => api.seatTable(tableId, guestCount),
    confirmed: (response) => {
      updateStore((draft) => {
        draft.tableState[tableId] = response.state;
      });
      settled(tableId);
      tableReacts("REACTION_TRIGGER_ORDER_OPENED", tableId);
      if (guestCount !== undefined) {
        for (const step of seatSteps()) {
          tableReacts("REACTION_TRIGGER_STEP_COMPLETED", tableId, step);
        }
      }
    },
    reread: rereadOrders,
  }).then(
    () => true,
    () => {
      refused();
      return false;
    },
  );
  seats.set(tableId, seat);
}

// Adds one of the store's menu items to a table, or to a walk-in held under `tableId`. An item the
// price book says cannot be sold is refused before anything is painted.
export async function addItem(
  tableId: string,
  item: MenuItemResponse,
  choices: readonly Choice[] = [],
  note?: string,
  menu?: MenuView,
): Promise<void> {
  if (!item.available || item.tax_rate === undefined || item.tax_rate === null) {
    throw new Error(`${item.display_name} is not sellable`);
  }
  const rate = item.tax_rate;
  const walkIn = walkInOrder(tableId);
  // A walk-in's line names no price (the edge prices it at its own channel), so only a table's is
  // priced here.
  // The options as the edge's line takes them: once per unit in `modifier_menu_item_ids`
  // (ADR-0127), and as a tree in `modifier_choices` (ADR-0291), which the edge prices and checks.
  const modifiers = flatModifiers(choices);
  const unitPrice =
    walkIn !== undefined ? item.unit_price : menu === undefined ? withModifiers(item, modifiers) : unitPriceWith(item, choices, menu);
  const place = placeOf(tableId, item, walkIn);
  if (await raisedRepeat(tableId, { item, choices, note, unitPrice, ...place })) {
    return;
  }
  const ghost = `${PENDING}${(provisionalCount += 1)}`;
  const line: OrderLine = {
    orderLineId: ghost,
    orderId: state.tableOrder[tableId] ?? `${PENDING}order:${tableId}`,
    name: item.display_name,
    quantityMilli: 1000,
    // Never shown while the line is sending; the edge's event brings the line's own figure.
    lineTotal: unitPrice,
    state: "ORDER_LINE_STATE_ADDED",
    ...place,
    modifierMenuItemIds: modifiers,
    // The tree, so the line reads nested before the edge's event brings its own.
    modifierChoices:
      choices.length === 0
        ? undefined
        : choices.map((choice) => ({
            menuItemId: choice.menuItemId,
            groupId: choice.groupId,
            quantity: choice.quantity,
            parent: choice.parent,
            name: menu?.items.get(choice.menuItemId)?.display_name ?? choice.menuItemId,
          })),
    notePresent: note !== undefined,
    note,
    menuItemId: item.menu_item_id,
    pending: true,
  };
  updateStore((draft) => {
    draft.lines[ghost] = line;
  });
  // A table still being seated takes the line once the seat is confirmed; a refused seat has kept the
  // line in its note already.
  const seating = seats.get(tableId);
  if (seating !== undefined && !(await seating)) {
    return;
  }
  await editWrite("sales.line.add", {
    undo: (caught) => {
      updateStore((draft) => {
        delete draft.lines[ghost];
      });
      learnMissingGuests(tableId, caught);
    },
    send: () =>
      walkIn === undefined
        ? api.addLine(tableId, { ...tableLine(item, rate, unitPrice, line), ...choicesField(choices) })
        : api.addOrderLine(walkIn, { ...counterLine(item, line), ...choicesField(choices) }),
    confirmed: (response) => addConfirmed(tableId, walkIn, ghost, line, response),
    reread: rereadOrders,
  });
}

/**
 * Whose dish a line is, where the store assigns seats and a server has said (never on a walk-in),
 * and the course the catalog puts the item on, where the store runs courses (ADR-0130).
 */
function placeOf(tableId: string, item: MenuItemResponse, walkIn: string | undefined): { seat: number | undefined; courseId: string | undefined } {
  return {
    seat: walkIn === undefined && state.seatsEnabled ? state.seatForTable[tableId] : undefined,
    courseId: state.coursesEnabled ? (item.course_id ?? undefined) : undefined,
  };
}

/** A repeat tap raises the identical unsent line rather than adding one (`./repeat-tap`); whether it did. */
async function raisedRepeat(tableId: string, wanted: Wanted): Promise<boolean> {
  const same = repeatOf(linesForTable(tableId), wanted);
  if (same === undefined) {
    return false;
  }
  await setQuantity(same.orderLineId, same.quantityMilli + 1000);
  return true;
}

// The edge took the line: it replaces the provisional one, unless the edge's event got here first.
function addConfirmed(
  tableId: string,
  walkIn: string | undefined,
  ghost: string,
  line: OrderLine,
  response: { order_id: string; order_line_id: string; state: string },
): void {
  updateStore((draft) => {
    delete draft.lines[ghost];
    draft.tableOrder[tableId] = response.order_id;
    if (walkIn === undefined) {
      draft.orderTable[response.order_id] = tableId;
    }
    // Unless the edge's event got here first, the line waits for it, still sending.
    draft.lines[response.order_line_id] ??= {
      ...line,
      orderLineId: response.order_line_id,
      orderId: response.order_id,
      state: response.state,
    };
  });
  awaitEvent(response.order_line_id);
  if (walkIn === undefined) {
    tableReacts("REACTION_TRIGGER_LINE_ADDED", tableId);
  }
}

/**
 * Fires a package reaction's trigger for a table's order, once the edge confirmed the act
 * (`./reactions.ts`): never on the tap, which the edge's answer always follows.
 */
export function tableReacts(
  trigger: string,
  tableId: string,
  extra: { readonly flowId?: string; readonly stepId?: string; readonly screenId?: string; readonly billId?: string } = {},
): void {
  if (!hasReactions()) {
    return;
  }
  const orderId = state.tableOrder[tableId];
  const lines = Object.values(state.lines).filter((line) => line.orderId === orderId).length;
  react(trigger, {
    ...extra,
    tableId,
    orderId: orderId?.startsWith(PENDING) === true ? undefined : orderId,
    channel: "SALES_CHANNEL_DINE_IN",
    facts: tableFacts(tableId, lines),
  });
}

// One of the dish at the table's price book: its own price plus each chosen modifier's, which is
// how a large costs more than a small (ADR-0063). A table's line is priced here, by the device, and
// the edge records what it is sent, so a till that sent the dish's price alone charged the size
// shown on the picker to nobody (pilot run 2, N2). A modifier the price book does not hold cannot
// be priced, and is refused before anything is painted, as an unsellable dish is. A walk-in's line
// names no price: the edge prices it, modifiers and all (ADR-0146).
function withModifiers(item: MenuItemResponse, modifiers: string[]): Money {
  let unitPrice: Money = item.unit_price;
  for (const modifierId of modifiers) {
    const modifier = state.menu.find((candidate) => candidate.menu_item_id === modifierId);
    if (modifier === undefined) {
      throw new Error(`${item.display_name} cannot be priced with that choice`);
    }
    unitPrice = addMoney(unitPrice, modifier.unit_price);
  }
  return unitPrice;
}

// The options as a tree, when there are any: an edge older than the field ignores it and reads the
// flat list, which still names every choice once per unit.
function choicesField(choices: readonly Choice[]): { modifier_choices?: ReturnType<typeof wireChoices> } {
  return choices.length === 0 ? {} : { modifier_choices: wireChoices(choices) };
}

// The request for a table's line: the price book's figures, with the modifiers' prices in them.
function tableLine(
  item: MenuItemResponse,
  rate: NonNullable<MenuItemResponse["tax_rate"]>,
  unitPrice: Money,
  line: OrderLine,
): LineRequest {
  return {
    menu_item_id: item.menu_item_id,
    display_name: item.display_name,
    quantity: { milli: 1000 },
    unit_price: unitPrice,
    line_total: unitPrice,
    tax_class_id: item.tax_class_id,
    tax_rate: rate,
    seat: line.seat,
    course_id: line.courseId,
    modifier_menu_item_ids: line.modifierMenuItemIds,
    note_present: line.notePresent === true,
    note: line.note,
  };
}

// The request for a walk-in's line, which names no price: the edge prices it at the order's own
// channel (ADR-0146).
function counterLine(item: MenuItemResponse, line: OrderLine): OrderLineRequest {
  return {
    menu_item_id: item.menu_item_id,
    // An open-price item's price, as the cashier typed it (ADR-0222 decision 4); the edge bounds it.
    typed_unit_price: takeTypedPrice(item.menu_item_id),
    quantity: { milli: 1000 },
    course_id: line.courseId,
    modifier_menu_item_ids: line.modifierMenuItemIds,
    note_present: line.notePresent === true,
    note: line.note,
  };
}

// Sets how many of a line, shown at once and sending until the edge's event brings its figure.
export async function setQuantity(lineId: string, quantityMilli: number): Promise<void> {
  const before = state.lines[lineId];
  if (before === undefined) {
    return;
  }
  const was = { quantityMilli: before.quantityMilli, pending: before.pending };
  await editWrite("sales.line.set_quantity", {
    paint: () => {
      updateStore((draft) => {
        const held = draft.lines[lineId];
        if (held !== undefined) {
          held.quantityMilli = quantityMilli;
          held.pending = true;
        }
      });
      return () =>
        updateStore((draft) => {
          const held = draft.lines[lineId];
          if (held !== undefined) {
            held.quantityMilli = was.quantityMilli;
            held.pending = was.pending;
          }
        });
    },
    send: () => api.setLineQuantity(lineId, { quantity: { milli: quantityMilli } }),
    confirmed: (line) => {
      updateStore((draft) => {
        const held = draft.lines[line.order_line_id];
        if (held !== undefined) {
          held.state = line.state;
        }
      });
      awaitEvent(lineId);
    },
    reread: rereadOrders,
  });
}

// Moves the guests and their order to another table, at once; a refusal moves them back.
export async function moveTable(from: string, to: string): Promise<void> {
  const order = state.tableOrder[from];
  const was = { from: state.tableState[from], to: state.tableState[to] };
  await editWrite("sales.order.transfer", {
    paint: () => {
      if (order !== undefined) {
        updateStore((draft) =>
          moveOrder(draft, order, from, to, "TABLE_STATE_NEEDS_CLEANING", "TABLE_STATE_OCCUPIED"),
        );
      }
      return () => {
        if (order !== undefined) {
          updateStore((draft) =>
            moveOrder(draft, order, to, from, was.to ?? "TABLE_STATE_FREE", was.from ?? "TABLE_STATE_OCCUPIED"),
          );
        }
      };
    },
    send: () => api.transferTable(from, to),
    confirmed: (response) =>
      updateStore((draft) =>
        moveOrder(draft, response.order_id, from, to, response.from_table.state, response.to_table.state),
      ),
    reread: rereadOrders,
  });
}
