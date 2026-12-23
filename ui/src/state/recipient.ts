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

/** What the recipient card holds: the order its fields belong to, and whether it read its recipient. */
export interface RecipientHold {
  readonly orderId: string | null;
  readonly read: boolean;
}

/**
 * The card's next step when it shows or hides, or its order changes: empty the fields only for a
 * new order, and read the recipient once per order, when the card shows. A card that hides and shows
 * again for the same order (a live read that briefly misses the order's channel) keeps what was
 * typed and reads nothing.
 */
export function recipientStep(
  held: RecipientHold,
  visible: boolean,
  orderId: string,
): { readonly hold: RecipientHold; readonly clear: boolean; readonly fetch: boolean } {
  const clear = held.orderId !== orderId;
  const wasRead = clear ? false : held.read;
  const fetch = visible && !wasRead;
  return { hold: { orderId, read: wasRead || fetch }, clear, fetch };
}

