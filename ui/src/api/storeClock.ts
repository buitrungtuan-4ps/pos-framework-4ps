// The store server's clock, as this device reads it. A ticket's fire time is the store server's, and
// a tablet minutes off would call every ticket late, or none. Every answer carries the server's time
// in its `Date` header, so the device learns how far off it is and nothing is asked for it.

import { createSignal } from "solid-js";

// `Date` is in whole seconds and an answer takes a moment to arrive, so a smaller difference is not
// a wrong clock. Following it would make every age jump by a second now and then.
const NOISE_MS = 2_000;

const [offset, setOffset] = createSignal(0);

/** Learns the store server's time from an answer that names it. */
export function observeStoreClock(response: Response): void {
  // Half a second on: the header's second is, on average, half gone.
  const seen = Date.parse(response.headers.get("date") ?? "") + 500 - Date.now();
  if (Math.abs(seen - offset()) > NOISE_MS) {
    setOffset(seen);
  }
}

/** The store server's time at `deviceTime` on this device, in milliseconds. */
export function storeTime(deviceTime: number): number {
  return deviceTime + offset();
}
