// The time an age is counted from on a live list.
//
// A list read again in place keeps the rows that did not change, and "seen 2 minutes ago" is not in
// the row: left to the row, the age of a store that went quiet would stop growing. So an age reads
// this, and every read of a list moves it.

import { createSignal } from "solid-js";

const [nowMs, setNowMs] = createSignal(Date.now());

/** Moves the time ages are counted from to now. */
export const tick = () => void setNowMs(Date.now());

/** How long ago, in seconds, `atMs` was, never negative: a store's clock may run ahead. */
export const ageAt = (atMs: number): number => Math.max(0, (nowMs() - atMs) / 1000);
