// That something happened to an order or a bill, on any device: the live link's events counted, for a
// list the edge assembles and the till cannot work out from the event itself (`./counter-list`).

import { createSignal } from "solid-js";

const [ordersMoved, setOrdersMoved] = createSignal(0);

/** Changes with each event about an order, its lines or its bill. */
export { ordersMoved };

/** Counts `eventType` where it is about an order or a bill. */
export function noteOrdersMoved(eventType: string): void {
  if (/^(sales\.order|billing\.)/.test(eventType)) {
    setOrdersMoved((count) => count + 1);
  }
}
