// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The page's one store (ADR-0324 decision 1). A region watches the keys it draws and repaints once
// per turn, only when one changed. A change is a new value: an order is a new array, never edited.

const state = {
  strings: {},
  uiLanguage: "en",
  uiReady: false,
  menuLanguage: "en",
  phase: { key: "guest.loading", error: false },
  menu: null,
  failures: 0,
  cart: [],
  reference: null,
  notice: null,
  sending: false,
  followed: null,
  standing: null,
  view: "menu",
};
const watchers = [];

export const get = (key) => state[key];

export function set(changes) {
  const changed = Object.keys(changes).filter((key) => state[key] !== changes[key]);
  if (changed.length === 0) return;
  Object.assign(state, changes);
  for (const watcher of watchers) {
    if (watcher.queued || !watcher.keys.some((key) => changed.includes(key))) continue;
    watcher.queued = true;
    queueMicrotask(() => {
      watcher.queued = false;
      watcher.paint();
    });
  }
}

// Paints now, and again whenever one of `keys` changes.
export function watch(keys, paint) {
  watchers.push({ keys, paint, queued: false });
  paint();
}
