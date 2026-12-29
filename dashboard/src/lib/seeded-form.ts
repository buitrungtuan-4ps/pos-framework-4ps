// A form seeded from reads that land when they land, until someone edits it.
//
// The Settings area's node editors (step 4.3; ADR-0331 decision 8) open on the store's draft, else
// on what the store runs, and both arrive on their own time: the area re-reads its drafts after
// every save, apply or discard. Each editor used to re-seed its form on every read, so a read
// landing after someone had typed put the old values back, and Save draft sent the old ones (the QR
// limit in #1936's replay run). Four editors had the same few lines, so they live here.
//
// The rule: the form follows `seed` while `ready` holds and nobody has edited it; once someone has,
// it is theirs until they save it (`saved`, after which the next read seeds it again) or switch
// store (what was typed for one store is not another's).

import { type Accessor, createEffect, createSignal, on, untrack } from "solid-js";

import { storeId } from "../state/session";
import { useUnsaved } from "./unsaved";

export type SeededForm<T> = {
  /** What the form shows. */
  readonly value: Accessor<T>;
  /** What the person changes: reads no longer seed over it. */
  readonly set: (next: T) => void;
  /** The form was saved: the next read seeds it again. */
  readonly saved: () => void;
};

/**
 * A form that follows `seed` until it is edited.
 *
 * `seed` is read inside an effect, so whatever it reads (a draft list, a resource's value) re-seeds
 * the form when it changes. `ready` holds the seed back while a read is still on its way, so the
 * form does not open on defaults that are about to be replaced.
 */
export function createSeededForm<T>(seed: () => T, ready: () => boolean = () => true): SeededForm<T> {
  const [value, setValue] = createSignal<T>(untrack(seed));
  let edited = false;
  createEffect(on(storeId, () => (edited = false), { defer: true }));
  useUnsaved(() => edited);
  createEffect(() => {
    const next = seed();
    if (ready() && !edited) {
      setValue(() => next);
    }
  });
  return {
    value,
    set: (next) => {
      edited = true;
      setValue(() => next);
    },
    saved: () => {
      edited = false;
    },
  };
}
