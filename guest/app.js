// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The guest page (ADR-0224 decision 2): a guest at a table reads the menu, sends an order and follows
// it (ADR-0317), asked for nothing personal. The table's token rides the `#t=` fragment, never sent.
// A static shell of four independent regions (ADR-0324 decision 1): language bar, menu, order and
// its bar, status; each a module that repaints only when its own data in the store changed.

import { mountCart } from "./cart.js";
import { mountLanguages } from "./lang.js";
import { mountMenu } from "./menu.js";
import { follow, mountStatus } from "./status.js";
import { get, set, watch } from "./store.js";
import { LANGUAGES, known, limit, refusalOf, t, token, tokenHeaders } from "./ui.js";

let timer = null;
let reading = false;

async function loadStrings(language) {
  try {
    const response = await fetch(`/qr/i18n/${language}.json`);
    if (response.ok) set({ strings: await response.json(), uiLanguage: language });
  } catch {
    // The strings already loaded stay.
  }
  set({ uiReady: true });
  document.documentElement.lang = get("uiLanguage");
  document.title = t("guest.menu");
}

// The menu now; an unchanged one costs a `304` from the browser's cache (ADR-0316 decision 3).
function fetchMenu() {
  const query = new URLSearchParams({ lang: get("menuLanguage") });
  // At the old address, say so, so the console can ask for the code to be printed again (ADR-0332).
  const headers = location.pathname === "/qr/" ? { ...tokenHeaders(), "pos-guest-address": "table" } : tokenHeaders();
  return fetch(`/v1/qr/menu?${query}`, { headers }).catch(() => null);
}

function take(next, response) {
  for (const item of next.items) known.set(item.menu_item_id, item.name);
  set({ menu: next, menuTag: response.headers.get("etag") });
}

// Reads the menu in `language`, the page's words following it; whether it could be read.
async function load(language) {
  set({ menuLanguage: language });
  const base = language.split("-")[0];
  const words = LANGUAGES.includes(base) && base !== get("uiLanguage") ? loadStrings(base) : null;
  const response = await fetchMenu();
  await words;
  const next = response?.ok ? await response.json().catch(() => null) : null;
  if (!next) {
    const retry = unwell(response);
    set({ phase: { key: response ? await refusalOf(response) : "guest.offline", error: true, retry } });
    // Asked again, as a re-read is: one dropped request does not end the page.
    if (retry && !get("menu")) later(backoff(response, failed()));
    return;
  }
  set({ failures: 0 });
  take(next, response);
  schedule();
}

const unwell = (response) => !response || response.status >= 500 || response.status === 429;

function failed() {
  const failures = get("failures") + 1;
  set({ failures });
  return failures;
}

// After the n-th failure in a row: `refresh_secs × 2ⁿ`, at most 120 s, ±10% jitter, and no sooner
// than a `429`'s `Retry-After` (ADR-0324 decision 6).
function backoff(response, failures) {
  const wait = Math.min((get("menu")?.refresh_secs || 1) * 2 ** failures, 120) * (0.9 + Math.random() * 0.2);
  const asked = Number(response?.status === 429 ? response.headers.get("retry-after") : NaN);
  return Number.isFinite(asked) && asked > wait ? asked : wait;
}

// Reads the menu again; an unchanged one changes nothing in the store, so nothing repaints.
async function refresh() {
  if (!get("menu")) return get("phase").retry && load(get("menuLanguage"));
  if (reading) return;
  reading = true;
  window.clearTimeout(timer);
  const response = await fetchMenu();
  reading = false;
  if (!response || unwell(response)) return schedule(backoff(response, failed()));
  set({ failures: 0 });
  const next = response.ok ? await response.json().catch(() => null) : null;
  if (next && JSON.stringify(next) !== JSON.stringify(get("menu"))) take(next, response);
  schedule();
}

// The next re-read. `refresh_secs = 0` sets no timer (ADR-0316); a hidden page waits to be shown.
function schedule(seconds) {
  window.clearTimeout(timer);
  const every = get("menu")?.refresh_secs;
  if (Number.isInteger(every) && every > 0) later(seconds ?? every);
}

function later(seconds) {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => {
    if (document.visibilityState === "visible") refresh();
  }, seconds * 1000);
}

const key = `cart:${token}`;

// The order this tab kept, within the menu's bounds; a line whose dish has gone stays, marked.
function restore() {
  try {
    const saved = JSON.parse(window.sessionStorage.getItem(key) || "null");
    if (!saved || !Array.isArray(saved.cart)) return;
    const cart = saved.cart
      .filter((line) => typeof line.menu_item_id === "string" && Number.isInteger(line.quantity))
      .filter((line) => line.quantity >= 1 && line.quantity <= limit("max_line_quantity"))
      .filter((line) => Array.isArray(line.modifier_menu_item_ids))
      .slice(0, limit("max_lines"));
    set({
      cart,
      reference: typeof saved.reference === "string" ? saved.reference : null,
      followed: typeof saved.followed === "string" ? saved.followed : null,
      view: saved.reference && saved.followed === saved.reference ? "sent" : "menu",
    });
  } catch {
    // Nothing kept, or nothing readable: an empty order.
  }
}

function keep() {
  try {
    window.sessionStorage.setItem(key, JSON.stringify({ cart: get("cart"), reference: get("reference"), followed: get("followed") }));
  } catch {
    // A browser that keeps nothing keeps the order in this page alone.
  }
}

async function start() {
  const shell = (id) => document.getElementById(id);
  mountLanguages(shell("lang"), load);
  mountStatus(shell("status"));
  mountMenu(shell("menu"));
  mountCart(shell("order"), refresh);
  // Shown again: read at once, whatever the backoff.
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") refresh();
  });
  const tag = /^[A-Za-z0-9-]{1,35}$/.test(navigator.language || "") ? navigator.language : "en";
  const base = tag.split("-")[0];
  set({ uiLanguage: LANGUAGES.includes(base) ? base : "en" });
  // The page's words and the menu are requested together.
  const words = loadStrings(get("uiLanguage"));
  if (!token) {
    await words;
    return set({ phase: { key: "guest.no_table", error: true } });
  }
  // First, so an order already sent is followed even while the menu cannot be read.
  restore();
  watch(["cart", "reference", "followed"], keep);
  follow();
  await load(shell("menu")?.dataset.menuLanguage || tag);
  await words;
}

start();
