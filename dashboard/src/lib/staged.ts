// The form-driven edits HQ has made and not applied (ADR-0262 decision 1). The locale, the store's
// legal identity and its capabilities have no authoring copy on the cloud: the screen's form is the
// only place the edit lives. While such a screen is open, its publish bar registers the form's
// current arguments here, for the store in context; the pending-changes bar
// previews them like any other node and applies them through the node's own route, with the same
// body the screen's button sends. A copy from another store stages the nodes it may not write at
// once here too, so they are reviewed and applied like any other change.
//
// Memory only, never browser storage, and bounded: at most `MAX_STAGED` entries, the oldest dropped
// first. Leaving the page while one is pending asks first (`PendingBar`).

import { createSignal } from "solid-js";

/**
 * A node the bar can carry from memory: a form-driven one, or one a copy from another store staged
 * for a new store (channels, tender, its menu and its store-level settings, ADR-0262 decision 6).
 */
export type StagedNode = "locale" | "store_profile" | "capabilities" | "channels" | "tender" | "menu" | "settings";

/** One form's current state: the node, the store, and the publish body the form would send. */
export type Staged = {
  readonly node: StagedNode;
  readonly storeId: string;
  readonly args: unknown;
};

export const MAX_STAGED = 64;

const [entries, setEntries] = createSignal<readonly Staged[]>([]);

/** Records `entry`, replacing the same node at the same store, and keeps the newest `MAX_STAGED`. */
export function stage(entry: Staged): void {
  // A functional update: the publish bar's effect calls this, and reading the list there would make
  // the effect depend on what it writes.
  setEntries((current) =>
    [...current.filter((row) => !(row.node === entry.node && row.storeId === entry.storeId)), entry].slice(-MAX_STAGED),
  );
}

/** The entries staged for `storeId`. */
export function stagedFor(storeId: string): readonly Staged[] {
  return entries().filter((row) => row.storeId === storeId);
}

/** Forgets everything; for tests. */
export function clearStaged(): void {
  setEntries([]);
}
