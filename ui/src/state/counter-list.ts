// The orders waiting at the counter, kept up to date while their list is on screen. A kiosk's order,
// a delivery order, one a guest sent from a table's code or a walk-in from another till arrives
// without anybody touching this one, and the list used to be read only when the screen opened: such
// an order waited until the cashier left and came back, and one changed elsewhere kept its old total.
//
// An event about an order or a bill reads the list again, once for a burst of them; and it is read
// every `REFRESH_MS` besides, for what the live link did not bring. A read that fails keeps the list
// it had: an empty one says nobody is waiting, which is not what a failed read found.

import { createEffect, createSignal, on, onCleanup, onMount, type Accessor } from "solid-js";

import { api } from "../api/client";
import type { CounterOrder } from "../api/schemas";
import { ordersMoved } from "./orders-moved";
import { createScreenRead, type ScreenRead } from "./screen-read";

export const REFRESH_MS = 15_000;
/** How long after an event the read waits, for the rest of its burst: an order's lines come one by one. */
export const BURST_MS = 400;

export interface CounterList {
  /** The orders waiting, or null until the first read answers. */
  readonly orders: Accessor<CounterOrder[] | null>;
  readonly read: ScreenRead;
}

/**
 * Must be called while the counter screen is being created. `showing` is whether the list is on
 * screen: with an order's pad over it nothing is read. `onRead` gets each answer.
 */
export function createCounterList(showing: Accessor<boolean>, onRead: (orders: CounterOrder[]) => void): CounterList {
  const [orders, setOrders] = createSignal<CounterOrder[] | null>(null);
  const read = createScreenRead(
    () => api.openOrders(),
    (waiting) => {
      setOrders(waiting);
      onRead(waiting);
    },
  );
  const again = () => {
    if (showing()) {
      void read.run();
    }
  };
  let burst: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      ordersMoved,
      () => {
        burst ??= setTimeout(() => {
          burst = undefined;
          again();
        }, BURST_MS);
      },
      { defer: true },
    ),
  );
  onMount(() => void read.run());
  const timer = setInterval(again, REFRESH_MS);
  onCleanup(() => {
    clearInterval(timer);
    clearTimeout(burst);
  });
  return { orders, read };
}
