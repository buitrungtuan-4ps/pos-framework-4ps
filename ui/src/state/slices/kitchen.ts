// The kitchen boards: the fired lines still to make, as tickets, the queue numbers and each
// station's late threshold.

import { reconcile } from "solid-js/store";
import { DEFAULT_LATE_AFTER_SECONDS, type OrderLine, setState, state } from "./core";
import { tableLabel } from "./floor";
import { lineChoiceRows, noteLost } from "./order";

// The threshold the board marks a ticket at `stationId` late after: its station's, as the edge sent
// it, or the default for a station the store did not publish.
export function lateAfterSeconds(stationId: string | undefined): number {
  return (
    state.stations.find((station) => station.id === stationId)?.lateAfterSeconds ??
    DEFAULT_LATE_AFTER_SECONDS
  );
}

// Replaces the queue numbers the boards show (`./queue-numbers`).
export function setQueueNumbers(next: Record<string, number>): void {
  setState("queueNumbers", reconcile(next));
}

export interface KitchenLine {
  orderLineId: string;
  orderId: string;
  name: string;
  // The table's published label, or "" for a counter order, which sits on no table.
  tableLabel: string;
  // When the kitchen was asked for it, so the board can say how long it has been waiting. Absent
  // only for a line fired by an edge too old to send the field.
  firedTime?: string;
  // What was chosen, already in words. A board showing only "Margherita" cannot tell a 25cm from a
  // 30cm, which is the whole reason the edge captures them and the ticket printer prints them.
  modifiers: string[];
  // How many, in thousandths, as the line holds it.
  quantityMilli: number;
  // The guest's note, and whether the edge has lost one (ADR-0157).
  note?: string;
  noteLost: boolean;
}

// Whether a line is one the kitchen still has to make: fired, not yet bumped by any station, and on
// an order still owing money or on a paid order with no table, which is cooked after it is paid
// (ADR-0161).
function onTheBoard(line: OrderLine): boolean {
  return firedOnTheBoards(line) && state.bumped[line.orderLineId] === undefined;
}

// Fired, on an order the boards show, bumped or not.
function firedOnTheBoards(line: OrderLine): boolean {
  return (
    line.state === "ORDER_LINE_STATE_FIRED" &&
    (state.liveOrders[line.orderId] === true || state.kitchenOrders[line.orderId] === true)
  );
}

// Every fired line still on an open order — what the pass works from. A line whose order has
// settled drops out, because the order is done; a line a station has bumped
// (`kitchen.ticket.bumped`) drops out too, so a screen coming online after the bump agrees the
// ticket is made rather than re-showing it. Counter orders are included: the kitchen cooks those too.
export function firedLines(): KitchenLine[] {
  return Object.values(state.lines)
    .filter(onTheBoard)
    .map((line) => ({
      orderLineId: line.orderLineId,
      orderId: line.orderId,
      name: line.name,
      tableLabel: orderTableLabel(line.orderId),
      modifiers: lineChoiceRows(line).map((row) => row.text),
      firedTime: line.firedTime,
      quantityMilli: line.quantityMilli,
      note: line.note,
      noteLost: noteLost(line),
    }));
}

// The table an order sits on, by its published label, or "" for a counter order.
export function orderTableLabel(orderId: string): string {
  const table = state.orderTable[orderId];
  return table === undefined ? "" : tableLabel(table);
}

// One ticket on the kitchen board: an order's fired lines for one station and one course — what a
// cook makes together and bumps with one tap (`docs/ui-ux.md` §2: "cards by order and course").
export interface KitchenTicket {
  // Stable for as long as the ticket exists, so the board can keep its card rather than rebuild it.
  key: string;
  orderId: string;
  stationId?: string;
  // The table's published label, or "" for a counter order.
  tableLabel: string;
  // Its lines, in id order — the order they were typed.
  lineIds: string[];
  // When its oldest line was fired: what the ticket's age counts from.
  firedTime?: string;
}

function firedEarlier(candidate: string | undefined, held: string | undefined): boolean {
  if (candidate === undefined) {
    return false;
  }
  return held === undefined || Date.parse(candidate) < Date.parse(held);
}

// The kitchen board's tickets, oldest first — the one a cook should pick up next is the first one.
// Undated tickets (fired by an edge too old to say when) go last, and ties break on the key so the
// board does not reshuffle between two reads of the same state.
export function kitchenTickets(): KitchenTicket[] {
  const tickets = new Map<string, KitchenTicket>();
  for (const line of Object.values(state.lines)) {
    if (!onTheBoard(line)) {
      continue;
    }
    const key = `${line.orderId}|${line.stationId ?? ""}|${line.courseId ?? ""}`;
    let ticket = tickets.get(key);
    if (ticket === undefined) {
      ticket = {
        key,
        orderId: line.orderId,
        stationId: line.stationId,
        tableLabel: orderTableLabel(line.orderId),
        lineIds: [],
        firedTime: line.firedTime,
      };
      tickets.set(key, ticket);
    }
    ticket.lineIds.push(line.orderLineId);
    if (firedEarlier(line.firedTime, ticket.firedTime)) {
      ticket.firedTime = line.firedTime;
    }
  }
  const age = (ticket: KitchenTicket) =>
    ticket.firedTime === undefined ? Number.POSITIVE_INFINITY : Date.parse(ticket.firedTime);
  return [...tickets.values()]
    .map((ticket) => ({ ...ticket, lineIds: ticket.lineIds.sort() }))
    .sort((a, b) => age(a) - age(b) || a.key.localeCompare(b.key));
}

// One bump that can still be brought back (ADR-0364 decision 3): one tap's lines of one order, a card
// or a table sent away from the pass.
export interface BumpedTicket {
  key: string;
  orderId: string;
  // The table's published label, or "" for a counter order.
  tableLabel: string;
  bumpedTime: string;
  lineIds: string[];
  // Whole seconds left to bring it back.
  secondsLeft: number;
}

// The bumps that can still be brought back at `now` on the store server's clock, newest first; one station's, or every
// station's for "". The edge decides again when one is.
export function bumpedTickets(stationId: string, now: number): BumpedTicket[] {
  const tickets = new Map<string, BumpedTicket>();
  for (const line of Object.values(state.lines)) {
    const bumpedTime = state.bumped[line.orderLineId];
    if (!bumpedTime || !firedOnTheBoards(line) || (stationId !== "" && line.stationId !== stationId)) {
      continue;
    }
    // Two clocks that agree to a second can read a bump as just ahead: it has its whole time left.
    const waited = Math.max(0, now - Date.parse(bumpedTime));
    const secondsLeft = Math.min(state.recallSeconds, Math.ceil(state.recallSeconds - waited / 1000));
    if (secondsLeft <= 0) {
      continue;
    }
    const key = `${line.orderId}|${bumpedTime}`;
    const held = tickets.get(key);
    if (held === undefined) {
      const { orderId, orderLineId } = line;
      tickets.set(key, { key, orderId, tableLabel: orderTableLabel(orderId), bumpedTime, lineIds: [orderLineId], secondsLeft });
    } else {
      held.lineIds.push(line.orderLineId);
    }
  }
  return [...tickets.values()].sort(
    (a, b) => Date.parse(b.bumpedTime) - Date.parse(a.bumpedTime) || a.key.localeCompare(b.key),
  );
}
