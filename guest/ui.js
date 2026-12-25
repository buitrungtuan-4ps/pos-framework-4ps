// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// What the regions share: words, DOM building, the token, and the menu's bounds and money in integer
// minor units (ADR-0324 decisions 3, 4). Everything is built from DOM nodes, never from markup.

import { get } from "./store.js";

export const LANGUAGES = ["en", "vi", "ja"];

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

// Replaces one region's nodes (`null` skipped), giving focus back to the control that had it.
export function paint(region, nodes) {
  const focused = region.contains(document.activeElement) ? document.activeElement?.getAttribute("data-focus") : null;
  region.replaceChildren(...nodes.filter((node) => node !== null));
  const again = focused && [...region.querySelectorAll("[data-focus]")].find((node) => node.dataset.focus === focused);
  if (again && !again.disabled) again.focus();
}

// A language's own name, such as "Tiếng Việt" for `vi`, where the browser knows it.
export function languageName(language) {
  try {
    const name = new Intl.DisplayNames([language], { type: "language" }).of(language);
    return name ? name.charAt(0).toLocaleUpperCase(language) + name.slice(1) : language;
  } catch {
    return language;
  }
}

// Names joined as the page's language joins a list ("A, B and C").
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

export async function refusalOf(response, refusals = REFUSALS) {
  try {
    const body = await response.json();
    return refusals[body?.error?.status] || "guest.error";
  } catch {
    return "guest.error";
  }
}

// Every name this page has read, so a line whose dish has left the menu still says what it was.
export const known = new Map();

// The intake's bounds, from the menu answer (ADR-0324 decision 3); absent, the store checks them.
export function limit(name) {
  const value = get("menu")?.limits?.[name];
  return Number.isInteger(value) && value > 0 ? value : Infinity;
}

// The currency's decimals: as published, else the browser's count of digits; never a divisor.
export function exponentOf(code) {
  const published = get("menu")?.currency_exponent;
  if (Number.isInteger(published) && published >= 0 && published <= 9) return published;
  try {
    return new Intl.NumberFormat("en", { style: "currency", currency: code }).resolvedOptions().maximumFractionDigits;
  } catch {
    return 0;
  }
}

// Integer minor units written by splitting and grouping their digits with the store's published
// format (ADR-0136, ADR-0322); nothing is divided (ADR-0324 decision 4). TODO(ADR-0322): use
// `packages/shared/format/money.js` and its test vectors once on main and served to this page.
export function price(money) {
  const amount = money.amount_minor;
  if (!Number.isSafeInteger(amount)) return String(amount);
  const format = get("menu")?.number_format || {};
  const mark = (value, fallback) => (typeof value === "string" && [...value].length === 1 ? value : fallback);
  const decimal = mark(format.decimal_separator, ".");
  const group = mark(format.group_separator, ",");
  const size = Number.isInteger(format.digits_per_group) && format.digits_per_group > 0 ? format.digits_per_group : 3;
  const exponent = exponentOf(money.currency_code);
  const digits = String(Math.abs(amount)).padStart(exponent + 1, "0");
  const whole = digits.slice(0, digits.length - exponent);
  const groups = [];
  for (let end = whole.length; end > 0; end -= size) groups.unshift(whole.slice(Math.max(0, end - size), end));
  const number = groups.join(group) + (exponent > 0 ? decimal + digits.slice(digits.length - exponent) : "");
  const symbol = typeof format.currency_symbol === "string" && format.currency_symbol ? format.currency_symbol : null;
  const written = {
    SYMBOL_POSITION_BEFORE: `${symbol}${number}`,
    SYMBOL_POSITION_BEFORE_SPACED: `${symbol} ${number}`,
    SYMBOL_POSITION_AFTER: `${number}${symbol}`,
    SYMBOL_POSITION_AFTER_SPACED: `${number} ${symbol}`,
  }[format.symbol_position];
  // Fallback: the ISO code before the amount with a space, never a symbol guessed from the code.
  return (amount < 0 ? "-" : "") + (symbol && written ? written : `${money.currency_code} ${number}`);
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
