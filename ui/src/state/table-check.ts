// What a table owes right now, asked of the edge — the same `billing::assemble` the settle runs, so
// the guest is quoted the figure the bill will charge (roadmap-v3 E5).
//
// Until the order screen showed it, the only way to answer "how much so far?" was to press Take
// payment, and that **opens a bill**: a guest's question changed the order's state. The fingerprint
// below is what the edge would price differently — a line appearing, disappearing, or changing
// state — so the figure refreshes on every act without polling. A line still sending is left out:
// the edge has not priced it, and its confirmation re-reads.

import { createMemo, createResource, createSignal, onCleanup, untrack, type Accessor } from "solid-js";

import type { CheckResponse } from "../api/schemas";
import { afterPaint } from "../lib/after-paint";
import { PENDING, linesForTable, loadCheck, state } from "./store";

// The order a table's screen shows: the one the till holds for it, once the edge has opened it, and
// not once it has ended. Until the seat lands the edge may still point the table at the order it last
// paid, and a read then answered with that bill's figure, kept over the new order's empty screen
// because no line changed to read it again (found in the phase-11 demo). A paid table waiting to be
// cleaned shows no order either, so it is quoted none of the paid one's figure.
function orderShown(key: string): string | undefined {
  const order = state.tableOrder[key];
  return order === undefined || order.startsWith(PENDING) || state.liveOrders[order] === false
    ? undefined
    : order;
}

// Edge confirmations that change what a table owes without changing its lines' fingerprint: a void
// paints its line voided before it is sent, so the read the paint starts prices the void not yet
// made, and the confirmation, which leaves the line as painted, must read again (found in the
// phase-10 demo: the total kept the voided line until the screen was reloaded).
const [confirmations, setConfirmations] = createSignal(0);

// A read that failed is tried again on its own, a few times, a little later each time: a failed read
// used to wait for the next change, so when it was the last read (the line's own confirmation) the
// total stayed at "—" until somebody touched the order (found in CI: a replay whose one failing read
// was the last one). Bounded, so an edge that is down is not asked in a loop; any change still reads
// at once.
const RETRY_DELAYS_MS = [500, 1_000, 2_000] as const;

/** Says the edge has confirmed a write that changes a table's figure: every check reads again. */
export function checkChanged(): void {
  setConfirmations((count) => count + 1);
}

/** A table's check, as the order screen shows it. */
export interface TableCheck {
  /** The figure for the table shown now, or `undefined` until the edge has priced it. */
  readonly check: Accessor<CheckResponse | undefined>;
  /** Reads it again, after an act that changes the figure without changing a line. */
  readonly refetch: () => void;
}

/**
 * The check of the table `key` names, read while `reads` holds.
 *
 * - A read that fails is "no figure yet" rather than an error the resource keeps: a resource that
 *   has thrown stays errored, so one failed read used to leave the total at "—" through every read
 *   that followed. It is read again after [`RETRY_DELAYS_MS`], at most that many times in a row,
 *   and at once on the next change.
 * - The read leaves after the frame that shows the act that changed the figure (`afterPaint`), so
 *   that frame carries the act alone.
 * - The figure is kept with the table and the order it priced. A kept order screen that has just
 *   changed tables, or whose table has a new order, shows the dash until that order's figure lands,
 *   never the last one's, and a hidden one reads nothing (`../screens/kept.tsx`). A table with no
 *   order open on it reads nothing and shows the dash.
 */
export function createTableCheck(
  key: Accessor<string>,
  reads: Accessor<boolean>,
): TableCheck {
  const order = createMemo(() => orderShown(key()));
  // Bumped to read again after a failed read; `failedInARow` bounds it, and a figure resets it.
  const [retries, setRetries] = createSignal(0);
  let failedInARow = 0;
  let retryTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(retryTimer));
  const retryLater = () => {
    const delay = RETRY_DELAYS_MS[failedInARow];
    failedInARow += 1;
    if (delay !== undefined) {
      clearTimeout(retryTimer);
      retryTimer = setTimeout(() => setRetries((count) => count + 1), delay);
    }
  };
  const priceable = createMemo(() =>
    `${confirmations()}|${retries()}|${order() ?? ""}|` + linesForTable(key())
      .filter((line) => line.pending !== true)
      .map(
        (line) =>
          `${line.orderLineId}:${line.state}:${line.quantityMilli}`,
      )
      .join(","),
  );
  const [priced, { refetch }] = createResource(
    () => reads() && order() !== undefined && priceable(),
    async () => {
      const pricedKey = key();
      const pricedOrder = untrack(order);
      await afterPaint();
      // A screen hidden, or on another table or order, by the time the frame is drawn reads nothing:
      // it is read again when it shows, and a read of one it has left would be one too many.
      if (!untrack(reads) || untrack(key) !== pricedKey || untrack(order) !== pricedOrder) {
        return undefined;
      }
      return loadCheck(pricedKey).then(
        (totals) => {
          failedInARow = 0;
          return { key: pricedKey, order: pricedOrder, totals };
        },
        () => {
          retryLater();
          return undefined;
        },
      );
    },
  );
  return {
    check: () => {
      const figure = priced();
      return figure !== undefined && figure.key === key() && figure.order === order()
        ? figure.totals
        : undefined;
    },
    refetch: () => void refetch(),
  };
}
