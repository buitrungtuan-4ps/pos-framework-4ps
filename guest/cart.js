// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The order region (ADR-0324 decision 1): the bar pinned to the bottom, built once and updated in
// place. Its count, a polite live region, opens the lines as a sheet inside the bar.

import { follow } from "./status.js";
import { get, set, watch } from "./store.js";
import { SEND_REFUSALS, askedToWait, el, flash, land, limit, lineAvailable, lineTotal, listOf, nameOf, own, paint, price, refusalOf, t, token } from "./ui.js";

// What the last send came to no longer applies.
const change = (cart) => set({ cart, notice: null });

const same = (line, key) => JSON.stringify([line.menu_item_id, [...line.modifier_menu_item_ids].sort()]) === key;

export function add(item, modifiers) {
  const key = JSON.stringify([item.menu_item_id, [...modifiers].sort()]);
  const cart = get("cart");
  const found = cart.find((line) => same(line, key));
  if (found) change(cart.map((line) => (line === found ? { ...line, quantity: Math.min(limit("max_line_quantity"), line.quantity + 1) } : line)));
  else if (cart.length < limit("max_lines")) change([...cart, { menu_item_id: item.menu_item_id, quantity: 1, modifier_menu_item_ids: modifiers }]);
}

function lineRow(line, index) {
  const name = nameOf(line.menu_item_id);
  const names = [name, ...line.modifier_menu_item_ids.map(nameOf)].join(" + ");
  const gone = !lineAvailable(line);
  const by = (step) => () => {
    const cart = [...get("cart")];
    const quantity = Math.min(limit("max_line_quantity"), line.quantity + step);
    if (quantity < 1) cart.splice(index, 1);
    else cart[index] = { ...line, quantity };
    change(cart);
  };
  const fewer = el("button", { text: "−", focusKey: `fewer:${index}`, "aria-label": t("guest.decrease", { name }), onClick: by(-1) });
  const more = el("button", { text: "+", focusKey: `more:${index}`, "aria-label": t("guest.increase", { name }), onClick: by(1) });
  more.disabled = gone || line.quantity >= limit("max_line_quantity");
  const label = el("span", {}, [
    el("span", { ...own(), text: `${line.quantity} × ${names}` }),
    gone ? el("span", { text: ` — ${t("guest.sold_out")}` }) : null,
  ]);
  return el("div", { class: gone ? "line gone" : "line" }, [label, el("span", {}, [fewer, more])]);
}

// `refresh` reads the menu again, after a refused send.
let refresh = async () => {};

export function mountCart(region, reread) {
  refresh = reread;
  // Not modal: Send and the total stay in reach while it is open.
  const sheet = el("dialog", { id: "sheet", "aria-labelledby": "cart" });
  const count = el("button", { class: "count", "aria-live": "polite", "aria-controls": "sheet", "aria-expanded": "false",
    onClick: () => open(!sheet.open) });
  const open = (shown) => {
    const inside = sheet.contains(document.activeElement);
    if (shown) sheet.show();
    else sheet.close();
    count.setAttribute("aria-expanded", String(shown));
    if (shown) land(sheet);
    else if (inside) count.focus();
  };
  // From anywhere: the open sheet may cover the control that has focus.
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && sheet.open) open(false);
  });
  const total = el("span", { class: "total" });
  const send = el("button", { class: "primary", onClick: submit });
  const notice = el("div", { class: "notice" });
  paint(region, [el("div", { class: "bar" }, [sheet, notice, el("div", {}, [count, total, send])])]);
  let counted = 0;
  watch(["cart", "menu", "strings", "notice", "sending", "busy", "view"], () => {
    region.hidden = !get("menu") || get("view") === "sent";
    if (region.hidden) return open(false);
    const cart = get("cart");
    const said = get("notice");
    const blocked = cart.some((line) => !lineAvailable(line));
    const n = cart.reduce((sum, line) => sum + line.quantity, 0);
    const currency = get("menu").items[0]?.unit_price.currency_code;
    const sum = cart.reduce((all, line) => all + lineTotal(line), 0);
    count.textContent = t("guest.cart_count", { count: n });
    if (n > counted) flash(count);
    counted = n;
    total.textContent = currency ? `${t("guest.estimated_total")}: ${price({ currency_code: currency, amount_minor: sum })}` : "";
    send.textContent = get("sending") ? t("guest.sending") : t("guest.send");
    // Only marked while sending, so a refusal finds the focus where it was.
    send.setAttribute("aria-disabled", String(get("sending") || get("busy")));
    const held = document.activeElement === send;
    send.disabled = cart.length === 0 || blocked;
    if (held && send.disabled) count.focus();
    paint(notice, [
      get("busy") ? el("p", { class: "muted", role: "status", text: t("guest.too_many") })
        : said ? el("p", { class: "error", role: "alert", text: t(said.key, said.values) })
        : blocked ? el("p", { class: "error", role: "status", text: t("guest.cart_sold_out") }) : null,
    ]);
    paint(sheet, [
      el("h2", { id: "cart", text: t("guest.cart") }),
      ...(cart.length ? cart.map(lineRow) : [el("p", { class: "muted", text: t("guest.cart_empty") })]),
      cart.length >= limit("max_lines") ? el("p", { class: "muted", text: t("guest.cart_full") }) : null,
      el("p", { class: "muted", text: `${t("guest.total_note")} ${t("guest.pay_at_counter")}` }),
      el("button", { focusKey: "close", text: t("guest.close"), onClick: () => open(false) }),
    ]);
  });
}

// A repeated send with the same reference is the same order. Not every browser has `randomUUID`.
function newReference() {
  if (typeof crypto.randomUUID === "function") return crypto.randomUUID();
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

// After a refused send re-read the menu, name the line it now shows sold out.
function noticeOf(key) {
  const gone = get("cart").filter((line) => !lineAvailable(line)).map((line) => nameOf(line.menu_item_id));
  return key === "guest.not_now" && gone.length > 0 ? { key: "guest.refused_item", values: { name: listOf(gone) } } : { key };
}

async function submit() {
  const cart = get("cart");
  if (get("sending") || get("busy") || cart.length === 0) return;
  const reference = get("reference") || newReference();
  set({ sending: true, reference, notice: null });
  const response = await fetch("/v1/qr/orders", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      table_token: token,
      external_reference: reference,
      lines: cart.map((line) => ({
        menu_item_id: line.menu_item_id,
        quantity_milli: line.quantity * 1000,
        modifier_menu_item_ids: line.modifier_menu_item_ids,
      })),
      placed_at_ms: Date.now(),
    }),
  }).catch(() => null);
  const wait = askedToWait(response);
  if (wait) {
    // The store never saw it: the guest sends it after the wait, under the same reference.
    window.setTimeout(() => set({ busy: false }), wait * 1000);
    return set({ sending: false, busy: true });
  }
  if (response && !response.ok && response.status < 500) {
    const key = await refusalOf(response, SEND_REFUSALS);
    // Most likely a dish the till just ran out of: read again to show which.
    if (key === "guest.not_now") await refresh();
    // The store answered: that reference is spent, and a repeat only repeats the refusal.
    return set({ sending: false, notice: noticeOf(key), reference: null });
  }
  // With no answer, or a 5xx, the order may be queued: it is followed with the cart and its reference
  // kept until its status says (`status.js`), so nobody sends it twice or edits what was sent.
  set({ sending: false, followed: reference, standing: null, view: "sent", ...(response?.ok ? { cart: [], reference: null } : {}) });
  follow();
}
