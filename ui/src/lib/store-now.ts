// The store server's clock, ticking once a second while the caller is drawn (`../api/storeClock`): it
// dates every ticket, so it is what ages one.
//
// One timer for a whole board rather than one a ticket: the tickets all age together, and a board
// with twenty timers redraws twenty times a second for no more information.

import { createSignal, onCleanup } from "solid-js";

import { storeTime } from "../api/storeClock";

export function useStoreNow(): () => number {
  const [now, setNow] = createSignal(Date.now());
  const timer = setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(timer));
  return () => storeTime(now());
}
