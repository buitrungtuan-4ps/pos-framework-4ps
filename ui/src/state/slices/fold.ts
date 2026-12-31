// Folding the fan-out: each event the edge publishes, applied to the store, so what one device
// does appears on every other (ADR-0018). Fan-out payloads are untyped JSON, read field by field.

import { produce } from "solid-js/store";
import { reload } from "../engine";
import { recordGuests } from "../flows";
import { foldDishVoided, parseShares } from "../combo";
import { parseChoices } from "../line-choices";
import { noteOrdersMoved } from "../orders-moved";
import { closeBill, forgetLine, forgetLines, settleBill, voidBillClosed } from "../closing";
import type { ServerEvent } from "../../api/live";
import type { Money } from "../../lib/money";
import { type OrderLine, setState, state, updateStore } from "./core";
import { moveOrder } from "./floor";
import { confirmProvisional, keepLine, loadLiveOrders, setSoldOut } from "./order";
import { heardClosed, heardShift, loadDrawers, loadShift, ownDrawer } from "./shift";

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : null;
}

function str(source: Record<string, unknown>, key: string): string | null {
  const value = source[key];
  return typeof value === "string" ? value : null;
}

// A list read off a payload carries whatever the sender put in it, so the elements are checked one
// by one rather than asserted wholesale.
export function isString(value: unknown): value is string {
  return typeof value === "string";
}

function asMoney(value: unknown): Money | null {
  const object = record(value);
  if (object === null) {
    return null;
  }
  const currency = str(object, "currency_code");
  const amount = object["amount_minor"];
  if (currency === null || typeof amount !== "number") {
    return null;
  }
  return { currency_code: currency, amount_minor: amount };
}

// A table's order says how many guests sat down, if whoever seated them said: what a flow's
// guest-count step reads (`./flows.ts`). A walk-in's names no table and is no step's.
// An opened order: its guests, and for a delivery order a read of what is open, which names the
// vendor its badge shows (ADR-0248 decision 5). A count given after the seat names only its order
// (`sales.order.guests_counted`, ADR-0254): the latest wins, on every till.
function foldOpened(payload: Record<string, unknown>): void {
  const table = str(payload, "table_id") ?? state.orderTable[str(payload, "order_id") ?? ""] ?? null;
  const count = payload["guest_count"];
  if (table !== null) recordGuests(table, typeof count === "number" ? count : undefined);
  if (str(payload, "vendor_id") !== null) void loadLiveOrders();
}

// A line taken off before the kitchen saw it, on whichever till (ADR-0263): it leaves every screen,
// where a void stays struck through with its reason.
function foldRemoved(payload: Record<string, unknown>): void {
  const lineId = str(payload, "order_line_id");
  if (lineId !== null) setState(produce((draft) => forgetLine(draft, lineId)));
}

// A line taken off unsent, or one dish taken off a combo (`./combo`).
function foldLineOff(eventType: string, payload: Record<string, unknown>): void {
  if (eventType === "sales.order_line.removed") foldRemoved(payload);
  else updateStore((draft) => foldDishVoided(draft.lines, payload));
}

function onSalesTableOpened(payload: Record<string, unknown>): void {
  const table = str(payload, "table_id");
  const order = str(payload, "order_id");
  if (table !== null && order !== null) {
    setState(
      produce((draft) => {
        draft.tableState[table] = "TABLE_STATE_OCCUPIED";
        draft.tableOrder[table] = order;
        draft.orderTable[order] = table;
        draft.seatedAt[table] = new Date().toISOString();
      }),
    );
  }
}

// A guest's own order names its table on its `sales.order.opened` and nowhere else, so that is what
// seats it here, as on the edge (`seat_guest_order`). A waiter's order already sat down on its
// `sales.table.opened`, and seating it again changes nothing.
function onSalesOrderOpened(payload: Record<string, unknown>): void {
  foldOpened(payload);
  const table = str(payload, "table_id");
  const order = str(payload, "order_id");
  if (table !== null && order !== null) {
    setState(
      produce((draft) => {
        draft.tableState[table] = "TABLE_STATE_OCCUPIED";
        draft.tableOrder[table] = order;
        draft.orderTable[order] = table;
        draft.seatedAt[table] ??= new Date().toISOString();
      }),
    );
  }
}

// Staff refused a guest's order: its table goes back to the order it held before, if one is still
// owing there, and is free otherwise. The `sales.order.closed` that follows takes it off the boards.
function onSalesOrderRejected(payload: Record<string, unknown>): void {
  const order = str(payload, "order_id");
  const table = order === null ? undefined : state.orderTable[order];
  if (order === null || table === undefined || state.tableOrder[table] !== order) {
    return;
  }
  setState(
    produce((draft) => {
      delete draft.orderTable[order];
      const displaced = Object.keys(draft.orderTable).find(
        (other) => draft.orderTable[other] === table && draft.liveOrders[other] === true,
      );
      if (displaced === undefined) {
        delete draft.tableOrder[table];
        delete draft.seatedAt[table];
        draft.tableState[table] = "TABLE_STATE_FREE";
      } else {
        draft.tableOrder[table] = displaced;
        const owing = (draft.openBills[table] ?? []).length > 0;
        draft.tableState[table] = owing ? "TABLE_STATE_AWAITING_PAYMENT" : "TABLE_STATE_OCCUPIED";
      }
    }),
  );
}

function onSalesOrderClosed(payload: Record<string, unknown>): void {
  // An order that ended owing nothing: a table released with nothing sold on it (ADR-0163), or
  // a guest order staff refused. Either way it is off every board, and a table still showing it
  // lets go, as the edge's does.
  const order = str(payload, "order_id");
  if (order !== null) {
    setState(
      produce((draft) => {
        draft.liveOrders[order] = false;
        forgetLines(draft, order);
        const table = draft.orderTable[order];
        if (table !== undefined && draft.tableOrder[table] === order) {
          delete draft.tableOrder[table];
        }
        delete draft.orderTable[order];
      }),
    );
  }
}

function onSalesTableClosed(payload: Record<string, unknown>): void {
  const table = str(payload, "table_id");
  if (table !== null) {
    setState(
      produce((draft) => {
        draft.tableState[table] = "TABLE_STATE_FREE";
        delete draft.seatedAt[table];
      }),
    );
  }
}

function onSalesTableTransferred(payload: Record<string, unknown>): void {
  const order = str(payload, "order_id");
  const from = str(payload, "from_table_id");
  const to = str(payload, "to_table_id");
  if (order !== null && from !== null && to !== null) {
    setState(
      produce((draft) =>
        moveOrder(draft, order, from, to, "TABLE_STATE_NEEDS_CLEANING", "TABLE_STATE_OCCUPIED"),
      ),
    );
  }
}

// A guest's QR order that joined the table's order (ADR-0160 item 2), as it arrived or when
// staff confirmed it: its lines are the table's order's from now on, the table holds that
// order, and the guest's own order is off every board — the same fold the edge makes.
function onSalesTableMerged(payload: Record<string, unknown>): void {
  const target = str(payload, "target_order_id");
  const merged = str(payload, "merged_order_id");
  if (target !== null && merged !== null && target !== merged) {
    setState(
      produce((draft) => {
        let moved = false;
        for (const line of Object.values(draft.lines)) {
          if (line.orderId === merged) {
            line.orderId = target;
            moved = true;
          }
        }
        if (moved) {
          draft.liveOrders[target] = true;
        }
        draft.liveOrders[merged] = false;
        const table = draft.orderTable[merged];
        if (table !== undefined && draft.tableOrder[table] === merged) {
          draft.tableOrder[table] = target;
          draft.orderTable[target] = table;
        }
        delete draft.orderTable[merged];
      }),
    );
  }
}

function onSalesOrderLineAdded(payload: Record<string, unknown>): void {
  const line = readLine(payload);
  if (line !== null) {
    setState(
      produce((draft) => {
        confirmProvisional(draft, line);
        keepLine(draft, line);
        draft.liveOrders[line.orderId] = true;
      }),
    );
  }
}

function onSalesOrderLineFired(payload: Record<string, unknown>): void {
  const lineId = str(payload, "order_line_id");
  const firedAt = str(payload, "fire_time");
  const station = str(payload, "station_id");
  if (lineId !== null && state.lines[lineId] !== undefined) {
    setState(
      produce((draft) => {
        const line = draft.lines[lineId];
        if (line === undefined) {
          return;
        }
        line.state = "ORDER_LINE_STATE_FIRED";
        // The payload carries the edge's own `fire_time` — the value `/api/orders/live` serves
        // and a board that reloads counts from — so two boards, and one board before and after a
        // reload, agree. This device's clock is only the fallback for an event without it.
        line.firedTime = firedAt ?? new Date().toISOString();
        if (station !== null) {
          line.stationId = station;
        }
      }),
    );
  }
}

// A quantity somebody changed — on this device or another one. Folded for the same reason a
// void is: two servers on one table must not disagree about how many, and the running total on
// the order screen is derived from these lines.
// A new price (ADR-0219): the line's new total, as for a quantity.
function onLineChanged(payload: Record<string, unknown>): void {
  const lineId = str(payload, "order_line_id");
  const quantity = record(payload["quantity"]);
  const lineTotal = asMoney(payload["line_total"]);
  if (lineId !== null && state.lines[lineId] !== undefined) {
    if (quantity !== null && typeof quantity["milli"] === "number") {
      setState("lines", lineId, "quantityMilli", quantity["milli"]);
    }
    // The edge's figure is here, so a quantity this device changed is confirmed.
    setState("lines", lineId, { pending: false, ...(lineTotal === null ? {} : { lineTotal }) });
  }
}

// A void, from whichever device performed it (ADR-0115). Folded rather than only applied
// locally, so a second till showing the same table stops offering to fire a line a colleague
// has just cancelled — and so the kitchen board drops it, since `firedLines` keys on the state
// this sets.
function onSalesOrderLineVoided(payload: Record<string, unknown>): void {
  const lineId = str(payload, "order_line_id");
  if (lineId !== null && state.lines[lineId] !== undefined) {
    setState("lines", lineId, "state", "ORDER_LINE_STATE_VOIDED");
  }
}

// A line off unsent (ADR-0263), or one dish off a combo (ADR-0295 decision 9), from any till.
function onLineTakenOff(payload: Record<string, unknown>, eventType: string): void {
  foldLineOff(eventType, payload);
}

// A voided bill releases its table back to occupied: the money was never taken, and the order
// is still sitting there to be charged again. Only once nothing else on the table is open — a
// voided part of a split leaves the other parts owing.
function onBillingBillVoided(payload: Record<string, unknown>): void {
  const bill = str(payload, "bill_id");
  if (bill !== null) {
    setState(produce((draft) => voidBillClosed(draft, bill)));
  }
}

// Staff marked an item sold out (86) — here or on any other till — so it greys out at once.
function onInventoryItemSoldOut(payload: Record<string, unknown>): void {
  const item = str(payload, "menu_item_id");
  if (item !== null) {
    setSoldOut(item, true);
  }
}

// And brought it back. Shown sellable at once, then the price book is read again: whether it
// can be sold also depends on what the console published, which this event does not say.
function onInventoryItemRestored(payload: Record<string, unknown>): void {
  const item = str(payload, "menu_item_id");
  if (item !== null) {
    setSoldOut(item, false);
    void reload("menu");
  }
}

// The frame names the time of the bump; a line already bumped keeps the time it holds.
function onKitchenTicketBumped(payload: Record<string, unknown>): void {
  const ids = payload["order_line_ids"];
  const at = str(payload, "bumped_time") ?? "";
  if (Array.isArray(ids)) {
    setState(
      produce((draft) => {
        for (const id of ids) {
          if (typeof id === "string") {
            draft.bumped[id] ||= at;
          }
        }
      }),
    );
  }
}

// A ticket brought back (ADR-0364): its lines are on every board again, with the guest notes the frame
// carries, since a paid order's are on no read while it is bumped.
function onKitchenTicketRecalled(payload: Record<string, unknown>): void {
  const ids = payload["order_line_ids"];
  const notes = record(payload["notes"]);
  const order = str(payload, "order_id");
  updateStore((draft) => {
    for (const id of Array.isArray(ids) ? ids : []) {
      if (typeof id !== "string") {
        continue;
      }
      delete draft.bumped[id];
      const line = draft.lines[id];
      const note = notes?.[id];
      if (line !== undefined && typeof note === "string") {
        line.note = note;
      }
    }
    if (order !== null && payload["told_ready"] === true) {
      draft.toldReady[order] = true;
    }
  });
}

function onBillingBillOpened(payload: Record<string, unknown>): void {
  const bill = str(payload, "bill_id");
  const order = str(payload, "order_id");
  if (bill !== null && order !== null) {
    setState("billOrder", bill, order);
  }
  const table = order !== null ? state.orderTable[order] : undefined;
  if (bill !== null && table !== undefined) {
    setState(
      produce((draft) => {
        const open = draft.openBills[table] ?? [];
        if (!open.includes(bill)) {
          draft.openBills[table] = [...open, bill];
        }
        draft.tableState[table] = "TABLE_STATE_AWAITING_PAYMENT";
      }),
    );
  }
}

// A split closes its source, and its parts take its place (ADR-0128). The parts arrive first, on
// their own `billing.bill.opened` in the same commit, so all that is left is the source.
function onBillingBillSplit(payload: Record<string, unknown>): void {
  const source = str(payload, "source_bill_id");
  if (source !== null) {
    setState(produce((draft) => void closeBill(draft, source)));
  }
}

// A merge folds bills into the one the path named, which survives with their lines.
function onBillingBillMerged(payload: Record<string, unknown>): void {
  const merged = payload["merged_bill_ids"];
  if (Array.isArray(merged)) {
    setState(
      produce((draft) => {
        for (const id of merged.filter(isString)) {
          closeBill(draft, id);
        }
      }),
    );
  }
}

// The cash shift, so a shift opened, counted or closed on one device is the shift every other
// device shows (F4). Each carries its id under its own name — the payloads predate one field for
// it — and a counted event carries the count, never the expectation: the close is what reveals.
//
// Where the store keeps a drawer per till, the shift a device shows is its own till's, so an
// event about another till's drawer changes only the list of drawers (ADR-0167).
//
// An event about the shift already held moves only its state: the device that opened or counted
// it may already hold the edge's answer, whose figures the event does not carry, and the event
// can reach the live link after that answer. A shift not yet held is replaced and read back for
// its figures.
function onCashShiftOpened(payload: Record<string, unknown>): void {
  const shiftId = str(payload, "opened_shift_id");
  const own = ownDrawer(str(payload, "terminal_device_id"));
  if (shiftId !== null && own === true) {
    heardShift(shiftId, "SHIFT_STATE_OPEN");
  } else if (own === null) {
    void loadShift();
  }
  void loadDrawers(true);
}

// A count names the drawer's shift and no till: under a drawer per till it is this device's when
// the shift is the one it shows.
function onCashShiftCounted(payload: Record<string, unknown>): void {
  const shiftId = str(payload, "counted_shift_id");
  const counted = asMoney(payload["counted_amount"]);
  if (shiftId !== null) {
    const oneDrawer = state.drawers?.drawer_model === "DRAWER_MODEL_PER_STORE";
    if (oneDrawer || state.shift?.shiftId === shiftId) {
      heardShift(shiftId, "SHIFT_STATE_COUNTED", counted ?? undefined);
    } else if (state.drawers === null) {
      void loadShift();
    }
  }
  void loadDrawers(true);
}

// A paid in or out on any device: read the shift's totals back, rather than add the amount here,
// because the device that recorded it has already taken the totals from its own response.
function onCashDrawerPaid(payload: Record<string, unknown>): void {
  if (ownDrawer(str(payload, "terminal_device_id")) !== false) {
    void loadShift();
  }
  void loadDrawers(true);
}

function onCashShiftClosed(payload: Record<string, unknown>): void {
  const shiftId = str(payload, "closed_shift_id");
  const expected = asMoney(payload["expected_amount"]);
  const counted = asMoney(payload["counted_amount"]);
  const variance = asMoney(payload["variance"]);
  const own = ownDrawer(str(payload, "terminal_device_id"));
  if (shiftId !== null && own === true) {
    heardClosed(shiftId, expected, counted, variance);
  } else if (own === null) {
    void loadShift();
  }
  void loadDrawers(true);
}

function onBillingBillSettled(payload: Record<string, unknown>): void {
  const bill = str(payload, "bill_id");
  if (bill !== null) {
    setState(produce((draft) => settleBill(draft, bill)));
  }
}

// Each event the till folds, by its type. An event of any other type changes nothing here.
const FOLDS: ReadonlyMap<string, (payload: Record<string, unknown>, eventType: string) => void> = new Map([
  ["sales.table.opened", onSalesTableOpened],
  ["sales.order.opened", onSalesOrderOpened],
  ["sales.order.rejected_by_staff", onSalesOrderRejected],
  ["sales.order.guests_counted", foldOpened],
  ["sales.order.closed", onSalesOrderClosed],
  ["sales.table.closed", onSalesTableClosed],
  ["sales.table.transferred", onSalesTableTransferred],
  ["sales.table.merged", onSalesTableMerged],
  ["sales.order_line.added", onSalesOrderLineAdded],
  ["sales.order_line.fired", onSalesOrderLineFired],
  ["sales.order_line.repriced", onLineChanged],
  ["sales.order_line.updated", onLineChanged],
  ["sales.order_line.voided", onSalesOrderLineVoided],
  ["sales.order_line.removed", onLineTakenOff],
  ["sales.order_line.component_voided", onLineTakenOff],
  ["billing.bill.voided", onBillingBillVoided],
  ["inventory.item.sold_out", onInventoryItemSoldOut],
  ["inventory.item.restored", onInventoryItemRestored],
  ["kitchen.ticket.bumped", onKitchenTicketBumped],
  ["kitchen.ticket.recalled", onKitchenTicketRecalled],
  ["billing.bill.opened", onBillingBillOpened],
  ["billing.bill.split", onBillingBillSplit],
  ["billing.bill.merged", onBillingBillMerged],
  ["cash.shift.opened", onCashShiftOpened],
  ["cash.shift.counted", onCashShiftCounted],
  ["cash.drawer.paid_in", onCashDrawerPaid],
  ["cash.drawer.paid_out", onCashDrawerPaid],
  ["cash.shift.closed", onCashShiftClosed],
  ["billing.bill.settled", onBillingBillSettled],
]);

export function fold(event: ServerEvent): void {
  const payload = record(event.payload);
  if (payload === null) {
    return;
  }
  FOLDS.get(event.eventType)?.(payload, event.eventType);
  noteOrdersMoved(event.eventType);
}

function readLine(payload: Record<string, unknown>): OrderLine | null {
  const orderLineId = str(payload, "order_line_id");
  const orderId = str(payload, "order_id");
  const name = str(payload, "display_name");
  const lineTotal = asMoney(payload["line_total"]);
  const quantity = record(payload["quantity"]);
  const milli = quantity !== null && typeof quantity["milli"] === "number" ? quantity["milli"] : 1000;
  if (orderLineId === null || orderId === null || name === null || lineTotal === null) {
    return null;
  }
  const seat = payload["seat"];
  const chosen = payload["modifier_menu_item_ids"];
  return {
    orderLineId,
    orderId,
    menuItemId: str(payload, "menu_item_id") ?? undefined,
    name,
    quantityMilli: milli,
    lineTotal,
    state: "ORDER_LINE_STATE_ADDED",
    seat: typeof seat === "number" ? seat : undefined,
    // Absent on every line written before the field existed, and on every device that sends none.
    // An absent list is no modifiers, which is what the edge means by it too.
    modifierMenuItemIds: Array.isArray(chosen) ? chosen.filter(isString) : [],
    modifierChoices: parseChoices(payload["modifier_choices"]),
    componentShares: parseShares(payload["component_shares"]),
    // The course the adding device stamped, folded here for the reason the seat is: this is what a
    // *second* till has instead of the add it did not make, and without it that till's course
    // controls would not know which of its lines are starters.
    courseId: isString(payload["course_id"]) ? payload["course_id"] : undefined,
    // The frame carries the note beside the event's own fields; the log never does (ADR-0157).
    notePresent: payload["note_present"] === true,
    note: isString(payload["note"]) ? payload["note"] : undefined,
  };
}
