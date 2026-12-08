// A delivery order's recipient (ADR-0265): whether the store keeps one, from the menu read, and the
// read and the write. A recipient is personal data: the till holds it only on the order's screen,
// never in a store, a snapshot or a log, and it is shown only once the edge has kept it.

import { createSignal } from "solid-js";

import { api } from "../api/client";
import type { MenuResponse, RecipientBody } from "../api/schemas";

const [recipientsOn, setRecipientsOn] = createSignal(false);

/** Applies the menu read's flag; an edge older than it keeps no recipients here. */
export function applyRecipientFlag(response: MenuResponse): void {
  setRecipientsOn(response.delivery_recipient === true);
}

/** Whether staff may type a delivery order's recipient (`counter.delivery_recipient`). */
export function recipientsEnabled(): boolean {
  return recipientsOn();
}

/** The recipient kept for an order; empty where none is. */
export function readRecipient(orderId: string): Promise<RecipientBody> {
  return api.recipient(orderId);
}

/** Writes the recipient, or clears it with every part empty; resolves once the edge has kept it. */
export function writeRecipient(orderId: string, recipient: RecipientBody): Promise<void> {
  return api.setRecipient(orderId, recipient);
}
