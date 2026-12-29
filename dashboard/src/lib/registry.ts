// The chain's stores, read once and shared.
//
// The header's picker, the pending bar, the palette and most screens each need every store of the
// chain, to offer it or to turn an id into a name, and each read the whole list for itself: opening
// one screen read it three times, and the palette again after every pause in typing. At a thousand
// stores that is most of what the console asks the cloud for.
//
// Kept for a minute at most, so a store another admin adds appears without a reload, and dropped at
// once by whoever writes a store here (`forgetStores`) and by the session's end. Not for the Stores screen's own table: a row
// that is about to be edited has to carry its newest version.

import type { Store } from "../api/schemas";

const KEEP_MS = 60_000;

let kept: { readonly tenant: string; readonly at: number; readonly stores: Promise<Store[]> } | null = null;

/** `tenant`'s stores: the list already read or being read, else a new read through `api`. A read that fails is not kept. */
export function chainStores(api: { listStores: (tenant: string) => Promise<Store[]> }, tenant: string): Promise<Store[]> {
  if (kept !== null && kept.tenant === tenant && Date.now() - kept.at < KEEP_MS) {
    return kept.stores;
  }
  const mine = { tenant, at: Date.now(), stores: api.listStores(tenant) };
  kept = mine;
  mine.stores.catch(() => {
    if (kept === mine) {
      kept = null;
    }
  });
  return mine.stores;
}

/** Drops the list, after a store was created, renamed, moved, archived or restored. */
export function forgetStores(): void {
  kept = null;
}
