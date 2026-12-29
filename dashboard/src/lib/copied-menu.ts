// The menu a new store was given by copying another store, until it is applied there once.
//
// Everything else a copy carries is saved in the cloud, as the store's drafts (ADR-0331) or as
// settings not yet published (ADR-0323). A store names its menu only once one is published to it
// (ADR-0267), so until then the choice has nowhere in the cloud to wait. It waits here: memory only,
// at most `MAX_COPIED`, and asked about before the page is left (`PendingBar`). It is read only while
// the store names no menu of its own, so it can never put an old menu back.

import { createSignal } from "solid-js";

export const MAX_COPIED = 64;

const [menus, setMenus] = createSignal<readonly { readonly storeId: string; readonly menuId: string }[]>([]);

/** Remembers that `storeId` is to run `menuId`. */
export function copyMenu(storeId: string, menuId: string): void {
  setMenus((current) => [...current.filter((row) => row.storeId !== storeId), { storeId, menuId }].slice(-MAX_COPIED));
}

/** The menu copied for `storeId`, if any. */
export function copiedMenu(storeId: string): string | undefined {
  return menus().find((row) => row.storeId === storeId)?.menuId;
}

/** Forgets everything; for tests. */
export function clearCopiedMenus(): void {
  setMenus([]);
}
