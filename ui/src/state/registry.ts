// Every piece of store data the till draws, declared once (ADR-0173 decision 1).
//
// Each entry names its kind, where it is read, how its body is applied, whether the till waits for
// it, and which configuration nodes it derives from; `./engine` runs them all the same way.
//
// **Live entries are never kept on the device** (ADR-0173 decision 3): the session and its
// permissions, the drawers (which name the person a drawer is assigned to), the shift and the open
// orders are read from the edge every time. Only an entry of kind `configuration` may be, in the
// snapshot (`./snapshot`), and the floor opts out. A price book or the money settings from the
// snapshot are applied only once the edge confirms them; the layout and the reasons, which hold no
// money, are drawn from it at once.
//
// The nodes are the top-level nodes of the store's configuration each read is built from
// (`crates/pos-edge/src/config_client/apply.rs`). The price books also derive from settings,
// pricing and tender nodes, so they are read again for any changed node no other entry names. An
// entry read once too often costs one `304`; one read too rarely shows the old answer, so a node
// is only left off where the read cannot depend on it.

import { menuPath, type SessionState } from "../api/client";
import type {
  DrawersResponse,
  FloorResponse,
  LayoutResponse,
  LocaleResponse,
  MenuResponse,
  ReasonCodesResponse,
  ShiftResponse,
} from "../api/schemas";
import { configApplied, load, loadAll, register, type Entry } from "./engine";
import { readLiveOrders, type LiveOrdersRead } from "./live-orders-read";
import { noteLiveVendors } from "./order-vendors";
import { takeSession } from "./session";
import { applyPackage } from "./flows";
import { applyScreens } from "./package-screens";
import { applyReactions } from "./reactions";
import { applyLabels } from "./labels";
import { applyWording } from "../i18n";
import { applyCustomData } from "./custom-data";
import { bootTillRules } from "../rules/boot";
import { applyCountDenominations } from "./cash-count";
import { listsBeyondBuiltIns, offeredTypes } from "./order-channels";
import { applyMenuScreen } from "./menu-screen";
import {
  DELIVERY,
  DINE_IN,
  TAKEAWAY,
  applyDrawers,
  applyFloor,
  applyLayout,
  applyLiveOrders,
  applyLocale,
  applyMenu,
  applyReasonCodes,
  applyShift,
  setWalkInBook,
  walkInChannel,
} from "./store";

const ENTRIES: readonly Entry[] = [
  {
    key: "floor",
    kind: "configuration",
    path: () => "/api/floor",
    apply: (body) => applyFloor(body as FloorResponse),
    required: true,
    nodes: ["floor", "stations"],
    // Not kept: the read carries which tables are taken and since when, which is live. A copy
    // without them would draw every table free, and a `304` could not confirm one with them.
    persist: false,
  },
  {
    key: "menu",
    kind: "configuration",
    path: () => menuPath(),
    apply: (body) => {
      applyMenu(body as MenuResponse);
      // Whether walk-ins are eaten in is in this book, so the dining room's is read once it lands.
      void load("menu_dine_in");
      // A store that offers a delivery order type gets that book too, so a delivery order the
      // counter opens shows its menu (ux-store #9).
      void load("menu_delivery");
    },
    required: true,
    nodes: ["menu", "locale"],
    unclaimedNodes: true,
  },
  {
    key: "menu_takeaway",
    kind: "configuration",
    path: () => menuPath(TAKEAWAY),
    apply: (body) => setWalkInBook(TAKEAWAY, body as MenuResponse),
    required: false,
    nodes: ["menu", "locale"],
    unclaimedNodes: true,
  },
  {
    key: "menu_dine_in",
    kind: "configuration",
    path: () => menuPath(DINE_IN),
    apply: (body) => setWalkInBook(DINE_IN, body as MenuResponse),
    required: false,
    nodes: ["menu", "locale"],
    unclaimedNodes: true,
    // Only where the store's walk-ins are eaten in, or may be (ADR-0146).
    when: () => walkInChannel() !== "WALK_IN_CHANNEL_TAKEAWAY",
  },
  {
    key: "menu_delivery",
    kind: "configuration",
    path: () => menuPath(DELIVERY),
    apply: (body) => setWalkInBook(DELIVERY, body as MenuResponse),
    required: false,
    nodes: ["menu", "locale"],
    unclaimedNodes: true,
    // Only where New order offers an order type on the delivery channel (ADR-0260): a store that
    // lists none is never asked, so it opens no delivery order at the counter.
    when: () =>
      listsBeyondBuiltIns() && offeredTypes().some((offered) => offered.base_order_type === "ORDER_TYPE_DELIVERY"),
  },
  {
    key: "layout",
    kind: "configuration",
    path: () => "/api/layout",
    apply: (body) => {
      applyLayout(body as LayoutResponse);
      applyMenuScreen(body as LayoutResponse);
    },
    required: false,
    // The `menu_screen` node rides this read too (ADR-0312 decision 3).
    nodes: ["layout", "menu_screen"],
    // Where the buttons sit, and no price: drawn from the snapshot until the edge confirms it.
    drawStale: true,
  },
  {
    // The running package version's flows and reactions, which the till runs (ADR-0192 decision 3,
    // `./flows.ts`; ADR-0193 decision 5, `./reactions.ts`), and its screens, which it draws
    // (ADR-0190, `./package-screens.ts`). A store on the default package is answered `running: null`.
    key: "package",
    kind: "configuration",
    path: () => "/api/package",
    apply: (body) => {
      applyPackage(body);
      applyReactions(body);
      applyScreens(body);
      applyLabels(body);
      applyCustomData(body);
    },
    required: false,
    nodes: ["package"],
    // Steps and conditions, and no price: drawn from the snapshot until the edge confirms it.
    drawStale: true,
  },
  {
    key: "locale",
    kind: "configuration",
    path: () => "/api/locale",
    // The counting list (ADR-0186) is kept apart from the store's money settings by the size rule.
    apply: (body) => {
      applyLocale(body as LocaleResponse);
      applyCountDenominations((body as LocaleResponse).cash_count_denominations);
    },
    required: true,
    nodes: ["locale"],
  },
  {
    // HQ's corrections to the till's words (ADR-0273): text and no money, so drawn from the
    // snapshot at once, and kept, so the sign-in screens after a reload are worded too.
    key: "wording",
    kind: "configuration",
    path: () => "/api/wording",
    apply: (body) => applyWording(body),
    required: false,
    nodes: ["wording"],
    drawStale: true,
  },
  {
    key: "reason_codes",
    kind: "configuration",
    path: () => "/api/reason-codes",
    apply: (body) => applyReasonCodes(body as ReasonCodesResponse),
    required: false,
    // Which reasons a picker offers, and no money: drawn from the snapshot until confirmed.
    drawStale: true,
    // The reasons' names are in the store's language.
    nodes: ["reason_codes", "locale"],
  },
  {
    key: "session",
    kind: "live",
    path: () => "/api/session",
    apply: (body) => takeSession(body as SessionState),
    // Who is signed in and what they may do; the permissions are the published `permissions`
    // node, and the idle lock and opening float are settings (ADR-0158, ADR-0160). The device's
    // class is its till's, on the `devices` node (ADR-0201 decision 3).
    required: true,
    nodes: ["permissions", "devices"],
    unclaimedNodes: true,
  },
  {
    key: "drawers",
    kind: "live",
    path: () => "/api/shifts",
    apply: (body) => applyDrawers(body as DrawersResponse),
    // How many drawers the store keeps and how they are shared, which its settings decide
    // (ADR-0167).
    required: false,
    nodes: ["shift", "devices"],
    unclaimedNodes: true,
  },
  {
    key: "shift",
    kind: "live",
    path: () => "/api/shifts/current",
    apply: (body) => applyShift(body as ShiftResponse | null),
    required: false,
    // Whether the count is blind is a setting, so the expectation it carries can change.
    nodes: ["shift"],
  },
  {
    key: "live_orders",
    kind: "live",
    path: () => "/api/orders/live",
    read: readLiveOrders,
    apply: (body) => {
      applyLiveOrders(body as LiveOrdersRead);
      noteLiveVendors(body as LiveOrdersRead);
    },
    required: true,
    nodes: [],
  },
];

register(ENTRIES);

// Reads again what derives from the store's configuration: a `config_applied`, which names the
// nodes it changed where the edge can say (ADR-0160 item 7, ADR-0173).
export async function loadConfiguration(changed?: readonly string[]): Promise<void> {
  await configApplied(changed);
}

// Everything a device needs to sell: the configuration, the session, the drawers, the shift and
// what is open, but those in `except`, which the caller already holds.
//
// Two moments a device becomes able to sell have to load the same set: the boot gate, and signing
// in, which navigates client-side so `App`'s `onMount` does not run again.
export async function loadStore(except: readonly string[] = []): Promise<void> {
  try {
    await loadAll(except);
  } finally {
    // The till's rules module, once the store's own reads are out of the way (`../rules/boot.ts`).
    bootTillRules();
  }
}
