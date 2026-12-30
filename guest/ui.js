// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// What the regions share (ADR-0324 decisions 3, 4). Everything is built from DOM nodes, never markup.

import { formatMoney } from "./money.js";
import { get } from "./store.js";

// The languages the page has words in, as the cloud writes them into the shell.
export const LANGUAGES = (document.getElementById("app")?.dataset.languages || "en").split(" ");

// `lang` and `dir` for a name off a menu that is not in the page's language (WCAG 3.1.2).
export function own() {
  const { language } = get("menu");
  return language.split("-")[0] === get("uiLanguage") ? {} : { lang: language, dir: "auto" };
}

// The table's signed token, from the address's `#t=` fragment, which a browser never sends.
export const token = (() => {
  const match = /^#t=([A-Za-z0-9._-]{1,512})$/.exec(window.location.hash);
  return match ? match[1] : "";
})();

// A request header, out of logs and history (ADR-0324 decision 5); `EventSource` keeps the query.
export const tokenHeaders = () => ({ "pos-table-token": token });

export function t(key, values) {
  const strings = get("strings");
  let text = typeof strings[key] === "string" ? strings[key] : key;
  for (const [name, value] of Object.entries(values || {})) {
    text = text.split(`{${name}}`).join(String(value));
  }
  return text;
}

export function el(tagName, props, children) {
  const node = document.createElement(tagName);
  for (const [name, value] of Object.entries(props || {})) {
    if (name === "text") node.textContent = value;
    else if (name === "onClick") node.addEventListener("click", value);
    else if (name === "focusKey") node.dataset.focus = value;
    else node.setAttribute(name, value);
  }
  for (const child of children || []) if (child) node.appendChild(child);
  return node;
}

// Replaces one region's nodes (`null` skipped); focus stays on its control, or lands on the region.
export function paint(region, nodes) {
  const active = document.activeElement;
  const focused = region.contains(active) && active;
  region.replaceChildren(...nodes.filter((node) => node !== null));
  if (!focused) return;
  const key = focused.dataset.focus;
  const again = key && [...region.querySelectorAll("[data-focus]")].find((node) => node.dataset.focus === key);
  if (again && !again.disabled) again.focus();
  else land(region);
}

// Focus, whose control is gone, goes to a region's first heading or sentence.
export function land(region) {
  const first = region.querySelector("h1,h2,p");
  if (!first) return;
  first.tabIndex = -1;
  first.focus();
}

export function flash(node) {
  node.classList.remove("added");
  void node.offsetWidth;
  node.classList.add("added");
}

// A language's own name, where the browser knows it.
export function languageName(language) {
  try {
    const name = new Intl.DisplayNames([language], { type: "language" }).of(language);
    return name ? name.charAt(0).toLocaleUpperCase(language) + name.slice(1) : language;
  } catch {
    return language;
  }
}

export function listOf(names) {
  try {
    return new Intl.ListFormat(get("uiLanguage"), { type: "conjunction" }).format(names);
  } catch {
    return names.join(", ");
  }
}

export const REFUSALS = {
  PERMISSION_DENIED: "guest.no_table",
  NOT_FOUND: "guest.no_ordering",
  UNAVAILABLE: "guest.offline",
  FAILED_PRECONDITION: "guest.closed",
  RESOURCE_EXHAUSTED: "guest.too_many",
  INVALID_ARGUMENT: "guest.invalid",
};

// On a send, `FAILED_PRECONDITION` is most often a dish just run out, or a store just closed: say both.
export const SEND_REFUSALS = { ...REFUSALS, FAILED_PRECONDITION: "guest.not_now" };

// The seconds a `429` asks to wait, at most an hour, or 0.
export function askedToWait(response) {
  const asked = response?.status === 429 ? Number(response.headers.get("retry-after")) : 0;
  return asked > 0 ? Math.min(asked, 3600) : 0;
}

export async function refusalOf(response, refusals = REFUSALS) {
  if (response.status === 429) return "guest.too_many";
  try {
    const body = await response.json();
    return refusals[body?.error?.status] || "guest.error";
  } catch {
    return "guest.error";
  }
}

// Every name read, so a line whose dish has left the menu still says what it was.
export const known = new Map();

// The intake's bounds, from the menu answer (ADR-0324 decision 3); absent, the store checks them.
export function limit(name) {
  const value = get("menu")?.limits?.[name];
  return Number.isInteger(value) && value > 0 ? value : Infinity;
}

// The currency's decimals: as published, else the browser's count of digits; never a divisor.
function exponentOf(code) {
  const published = get("menu")?.currency_exponent;
  if (Number.isInteger(published) && published >= 0 && published <= 9) return published;
  try {
    return new Intl.NumberFormat("en", { style: "currency", currency: code }).resolvedOptions().maximumFractionDigits;
  } catch {
    return 0;
  }
}

// Money by the till's own formatter (ADR-0322 decision 4), in the store's published format, its marks
// checked here because the menu answer passes the node through whole.
export function price(money) {
  if (!Number.isSafeInteger(money.amount_minor)) return String(money.amount_minor);
  const published = get("menu")?.number_format || {};
  const mark = (value, fallback) => (typeof value === "string" && [...value].length === 1 ? value : fallback);
  const size = published.digits_per_group;
  const format = {
    ...published,
    decimal_separator: mark(published.decimal_separator, "."),
    group_separator: mark(published.group_separator, ","),
    digits_per_group: Number.isInteger(size) && size > 0 ? size : 3,
    currency_symbol: typeof published.currency_symbol === "string" ? published.currency_symbol : undefined,
  };
  return formatMoney(money, { exponent: exponentOf(money.currency_code), format });
}

export function itemById(id) {
  return get("menu").items.find((item) => item.menu_item_id === id);
}

// An item's groups as they stand on it (ADR-0291): its own counts and option prices.
export function rulesOf(item) {
  return (item.modifier_rules || [])
    .map((rule) => ({ rule, group: get("menu").modifier_groups.find((group) => group.modifier_group_id === rule.modifier_group_id) }))
    .filter((pair) => pair.group);
}

// A group's addition: `SUM`, `MAX`, or `AVERAGE_ROUND_UP` by integer ceiling division.
export function groupPrice(mode, prices) {
  if (prices.length === 0) return 0;
  const sum = prices.reduce((total, each) => total + each, 0);
  if (mode === "GROUP_PRICING_MODE_MAX") return Math.max(...prices);
  if (mode === "GROUP_PRICING_MODE_AVERAGE_ROUND_UP") {
    const remainder = sum % prices.length;
    const quotient = (sum - remainder) / prices.length;
    return remainder > 0 ? quotient + 1 : quotient;
  }
  return sum;
}

// Whether a line can be sent: its dish and options are on the menu and available (ADR-0316).
export function lineAvailable(line) {
  const base = itemById(line.menu_item_id);
  if (!base?.available) return false;
  const options = rulesOf(base).flatMap(({ rule }) => rule.options);
  return line.modifier_menu_item_ids.every((id) => {
    const option = options.find((each) => each.menu_item_id === id);
    return option ? option.available !== false && Boolean(itemById(id)?.available) : Boolean(itemById(id)?.available);
  });
}

export function nameOf(id) {
  return itemById(id)?.name ?? known.get(id) ?? t("guest.unavailable_item");
}

// An estimate in integer minor units; the store prices the order itself.
export function lineTotal(line) {
  const base = itemById(line.menu_item_id);
  if (!base) return 0;
  let unit = base.unit_price.amount_minor;
  const left = [...line.modifier_menu_item_ids];
  for (const { rule } of rulesOf(base)) {
    const prices = [];
    for (const option of rule.options) {
      for (let at = left.indexOf(option.menu_item_id); at !== -1; at = left.indexOf(option.menu_item_id)) {
        prices.push(option.price.amount_minor);
        left.splice(at, 1);
      }
    }
    unit += groupPrice(rule.pricing_mode, prices);
  }
  unit += left.reduce((sum, id) => sum + (itemById(id)?.unit_price.amount_minor ?? 0), 0);
  return unit * line.quantity;
}
