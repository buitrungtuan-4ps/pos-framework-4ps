// The counter's walk-ins (ADR-0146): the orders the till opens itself, the channel each opens on,
// and the price book each channel reads.

import { reconcile } from "solid-js/store";
import { api } from "../../api/client";
import { editWrite } from "../edge-write";
import { noteWalkInOpened } from "../live-orders-read";
import type { OrderRecording } from "../order-channels";
import type { MenuResponse } from "../../api/schemas";
import { setState, state } from "./core";
import { loadLiveOrders } from "./order";

// The key a walk-in order is held under in `tableOrder`, beside the real tables. A walk-in sits on no
// table, but the order screen and every helper it reads are keyed by one; giving the order a key of
// its own lets them all work on it unchanged, and the prefix keeps it from ever meeting a real table
// id, which is a ULID.
const WALK_IN = "walkin:";

export function walkInKey(orderId: string): string {
  return WALK_IN + orderId;
}

/** The order behind a walk-in key, or `undefined` for a real table. */
export function walkInOrder(key: string): string | undefined {
  return key.startsWith(WALK_IN) ? key.slice(WALK_IN.length) : undefined;
}

/** Holds an order under its walk-in key, so the order screen can reach it after a reload. */
export function holdWalkIn(orderId: string): void {
  if (state.tableOrder[walkInKey(orderId)] === undefined) {
    setState("tableOrder", walkInKey(orderId), orderId);
  }
}

/**
 * Opens a tableless order at the counter and returns its id (ADR-0146). The edge records it, gives
 * it the day's next queue number, and prices every line added to it at the order's own channel:
 * `channel` where the cashier asked the guest, and the store's walk-in channel otherwise.
 */
//
// An edge write (ADR-0196 decision 1): the draft walk-in on screen is its paint (`./draft-walk-in`),
// a refusal leaves the draft as it was, and no answer reads the open orders again.
export async function startWalkIn(channel?: string, recording?: OrderRecording): Promise<string> {
  const opened = await editWrite("sales.order.open", {
    send: () => api.openOrder(channel, recording),
    reread: () => void loadLiveOrders(),
  });
  holdWalkIn(opened.order_id);
  // The number the guest is called by, for the order screen's heading (UX Phase 1, ux-store #9).
  if (typeof opened.queue_number === "number") {
    setState("queueNumbers", opened.order_id, opened.queue_number);
  }
  if (channel !== undefined) {
    setState("walkInChannels", opened.order_id, channel);
    noteWalkInOpened(opened.order_id);
  }
  return opened.order_id;
}

// Records the channel the cashier opened a tableless order on, so its order screen shows that
// channel's book: a tab opened on the guest's answer, as a walk-in is above.
export function noteOrderChannel(orderId: string, channel: string): void {
  setState("walkInChannels", orderId, channel);
}

// The channels the counter reads a book for (ADR-0146): takeaway, the channel every walk-in took
// before a store could choose, and the dining room, for a store whose walk-ins are eaten in.
export const TAKEAWAY = "SALES_CHANNEL_TAKEAWAY";

export const DINE_IN = "SALES_CHANNEL_DINE_IN";

// A delivery order the counter opens, where the store offers a delivery order type (ADR-0260).
export const DELIVERY = "SALES_CHANNEL_DELIVERY";

// What a store may set its walk-ins to (ADR-0160 decision 2).
const WALK_IN_CHANNELS: readonly string[] = [
  "WALK_IN_CHANNEL_TAKEAWAY",
  "WALK_IN_CHANNEL_DINE_IN",
  "WALK_IN_CHANNEL_ASK",
];

// The channel the counter opens a walk-in on, as the edge sent it with the price book (ADR-0160
// decision 2), and takeaway where it sent none: an edge older than the setting opens every walk-in
// for takeaway.
export function walkInChannel(): string {
  return state.walkInChannel ?? "WALK_IN_CHANNEL_TAKEAWAY";
}

// The sales channel a walk-in opens on when the till names none: the dining room where the store
// eats its walk-ins in, and takeaway otherwise. Under `WALK_IN_CHANNEL_ASK` the till names the
// guest's answer, and only an older till names none; the edge then opens takeaway.
export function walkInSalesChannel(): string {
  return walkInChannel() === "WALK_IN_CHANNEL_DINE_IN" ? DINE_IN : TAKEAWAY;
}

// Whether the counter asks each walk-in guest whether they eat in or take away.
export function walkInAsks(): boolean {
  return walkInChannel() === "WALK_IN_CHANNEL_ASK";
}

// The sales channel a walk-in is on, whose book the order screen shows: the one it was opened on
// where the till knows it, and the store's walk-in channel otherwise.
export function walkInOrderChannel(orderId: string): string {
  return state.walkInChannels[orderId] ?? walkInSalesChannel();
}

// Whether a walk-in is eaten in, which the order screen says where the store asks: as the till
// opened it or the edge's live read names it, and `undefined` while the till does not know.
export function walkInEatenIn(orderId: string): boolean | undefined {
  const channel = state.walkInChannels[orderId];
  return channel === undefined ? undefined : channel === DINE_IN;
}

// The channel an edge sent, or `null` where it sent none the till knows.
export function readWalkInChannel(sent: unknown): string | null {
  return typeof sent === "string" && WALK_IN_CHANNELS.includes(sent) ? sent : null;
}

// Holds the book an edge served for `channel`, merged by id as the store's own book is.
// Applies one walk-in channel's price book (ADR-0146), from the engine's read.
export function setWalkInBook(channel: string, book: MenuResponse): void {
  setState("walkInMenu", channel, reconcile(book.items, { key: "menu_item_id" }));
  setState("walkInModifierGroups", channel, book.modifier_groups);
}
