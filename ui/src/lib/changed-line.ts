// The bill line a tap last added or changed, kept in view (`docs/ui-ux.md` §1 principle 9).
//
// Once a bill scrolls inside its own column, a dish added to a long bill lands below the column's
// edge: the tap worked and showed nothing, which is a silent tap. So the line whose quantity moved,
// or which is new, is marked `data-changed` and brought into view by the least distance, in the
// frame it is drawn (`./reveal.ts`). A bill already in view does not move.

import { createEffect, createSignal, on, type Accessor } from "solid-js";

import { reveal } from "./reveal";

/** What a line is compared by: its id and how many there are of it. */
type Counted = { readonly orderLineId: string; readonly quantityMilli: number };

/**
 * The id of the line in `lines` last added or changed, for the bill that `scope` names. Nothing is
 * marked when a bill is first drawn, or when `scope` moves to another bill: what was already on it
 * was not changed by this tap.
 */
export function createChangedLine(lines: Accessor<readonly Counted[]>, scope: Accessor<string>): Accessor<string | undefined> {
  // Told every time, so a second change to the same line brings it into view again.
  const [changed, setChanged] = createSignal<string | undefined>(undefined, { equals: false });
  let seen: Map<string, number> | undefined;
  createEffect(
    on(scope, () => {
      seen = undefined;
      setChanged(undefined);
    }),
  );
  // Each line's quantity read where it is tracked: a quantity change alone, a `+` or a repeat tap
  // that raises a line (ADR-0321 decision 6), changes no line's id, and `on` runs its body untracked.
  const counted = () => lines().map((line) => [line.orderLineId, line.quantityMilli] as const);
  createEffect(
    on(counted, (now) => {
      const before = seen;
      seen = new Map(now);
      if (before === undefined) {
        return;
      }
      for (let index = now.length - 1; index >= 0; index -= 1) {
        const [id, quantity] = now[index] ?? [];
        if (id !== undefined && before.get(id) !== quantity) {
          setChanged(id);
          return;
        }
      }
    }),
  );
  return changed;
}

/**
 * Brings the element inside `region` marked `data-changed` into view each time `changed` is told an
 * item, and again each time `shown` changes while one is marked: kept by the region that scrolls
 * (`../kit/ScrollRegion.tsx`) rather than by each item, so a bill that slides open shows its changed
 * line rather than its top. For a `ref`, inside its owner.
 */
export function keepChangedInView(region: HTMLElement, changed: Accessor<string | undefined>, shown: Accessor<unknown>): void {
  createEffect(() => {
    shown();
    if (changed() === undefined) {
      return;
    }
    const item = region.querySelector<HTMLElement>("[data-changed]");
    if (item !== null) {
      reveal(item);
    }
  });
}

/**
 * Brings the element inside `region` marked `data-changed` into view each time `changed` is told an
 * item, and again each time `shown` changes while one is marked: the same promise as `keepInView`,
 * kept by the region that scrolls (`../kit/ScrollRegion.tsx`) rather than by each item. For a `ref`,
 * inside its owner.
 */
export function keepChangedInView(region: HTMLElement, changed: Accessor<string | undefined>, shown: Accessor<unknown>): void {
  createEffect(() => {
    shown();
    if (changed() === undefined) {
      return;
    }
    const item = region.querySelector<HTMLElement>("[data-changed]");
    if (item !== null) {
      reveal(item);
    }
  });
}
