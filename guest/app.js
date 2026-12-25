// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The guest page (ADR-0224 decision 2): a guest at a table reads the menu, sends an order and follows
// it (ADR-0317). It
// asks for nothing personal and keeps the order in this browser tab until it is sent. The table's
// signed token is in the address's `#t=` fragment, which a browser never sends to a server, so it
// reaches the cloud only as the menu read's and the order's own credential.
//
// Everything drawn is built from DOM nodes and `textContent`: no markup is ever made from text the
// server or the address carried. Every string goes through a translation key.

"use strict";

(() => {
  const LANGUAGES = ["en", "vi", "ja"];
  const app = document.getElementById("app");

  let strings = {};
  let menu = null;
  let cart = [];
  let reference = null;
  let sending = false;
  // What went wrong with the last send, drawn in the bar above Send, where the guest's thumb is.
  let notice = null;
  // The order this tab sent last and follows, and where it stands (ADR-0317).
  let followed = null;
  let standing = null;
  let follower = null;
  let pollTimer = null;
  // Every name this page has read, so a line whose dish has left the menu still says what it was.
  const known = new Map();
  let refreshTimer = null;
  // Re-reads that failed in a row (no answer, `5xx` or `429`), and whether one is in flight.
  let failures = 0;
  let reading = false;

  const token = (() => {
    const match = /^#t=([A-Za-z0-9._-]{1,512})$/.exec(window.location.hash);
    return match ? match[1] : null;
  })();
  const tag = /^[A-Za-z0-9-]{1,35}$/.test(navigator.language || "") ? navigator.language : "en";
  let uiLanguage = LANGUAGES.includes(tag.split("-")[0]) ? tag.split("-")[0] : "en";
  let menuLanguage = tag;

  function t(key, values) {
    let text = typeof strings[key] === "string" ? strings[key] : key;
    for (const [name, value] of Object.entries(values || {})) {
      text = text.split(`{${name}}`).join(String(value));
    }
    return text;
  }

  function el(tagName, props, children) {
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

  // Every tap redraws the page; the control that had focus gets it back, so a keyboard or screen
  // reader user stays where they were instead of being sent back to the top.
  function show(...nodes) {
    const focused = document.activeElement?.dataset?.focus;
    app.replaceChildren(...nodes);
    const again = focused && [...app.querySelectorAll("[data-focus]")].find((node) => node.dataset.focus === focused);
    if (again && !again.disabled) again.focus();
  }

  // A language's own name, such as "Tiếng Việt" for `vi`, where the browser knows it.
  function languageName(language) {
    try {
      const name = new Intl.DisplayNames([language], { type: "language" }).of(language);
      return name ? name.charAt(0).toLocaleUpperCase(language) + name.slice(1) : language;
    } catch {
      return language;
    }
  }

  async function loadStrings(language) {
    try {
      const response = await fetch(`i18n/${language}.json`);
      if (response.ok) {
        strings = await response.json();
        uiLanguage = language;
      }
    } catch {
      // The strings already loaded stay.
    }
    document.documentElement.lang = uiLanguage;
    document.title = t("guest.menu");
  }

  function message(key, isError) {
    show(el("p", { class: isError ? "error" : "muted", role: isError ? "alert" : "status", text: t(key) }));
  }

  // The bounds the intake holds an order to, as the menu answer says them (ADR-0324 decision 3):
  // the page restates none. A menu without them leaves the bound to the store, which checks it.
  function limit(name) {
    const value = menu?.limits?.[name];
    return Number.isInteger(value) && value > 0 ? value : Infinity;
  }

  // How many decimals the currency has: the store's published figure, else the browser's currency
  // data, read as a count of digits and never used to divide.
  function exponentOf(code) {
    const published = menu?.currency_exponent;
    if (Number.isInteger(published) && published >= 0 && published <= 9) return published;
    try {
      return new Intl.NumberFormat("en", { style: "currency", currency: code }).resolvedOptions().maximumFractionDigits;
    } catch {
      return 0;
    }
  }

  // Display only: the integer minor units the server sent, written with the store's published
  // number format (ADR-0136, ADR-0322) by working on the integer's decimal digits: split at the
  // exponent, grouped with the published marks. No amount is ever divided (ADR-0324 decision 4).
  // TODO(ADR-0322): switch to `packages/shared/format/money.js` and its shared test vectors once it
  // is on main and served to this page; this is the guest page's own copy until then.
  function price(money) {
    const amount = money.amount_minor;
    if (!Number.isSafeInteger(amount)) return String(amount);
    const format = menu?.number_format || {};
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

  function itemById(id) {
    return menu.items.find((item) => item.menu_item_id === id);
  }

  // The groups an item asks about, as they stand on it (ADR-0291): its own counts and each option's
  // price on it, so a combo's dish adds what the set says rather than its own price.
  function rulesOf(item) {
    return (item.modifier_rules || [])
      .map((rule) => ({ rule, group: menu.modifier_groups.find((group) => group.modifier_group_id === rule.modifier_group_id) }))
      .filter((pair) => pair.group);
  }

  // One group's addition over the prices of its chosen options, as the store adds it: `SUM` adds
  // them, `MAX` takes the dearest, `AVERAGE_ROUND_UP` the mean rounded up to the minor unit.
  function groupPrice(mode, prices) {
    if (prices.length === 0) return 0;
    const sum = prices.reduce((total, each) => total + each, 0);
    if (mode === "GROUP_PRICING_MODE_MAX") return Math.max(...prices);
    if (mode === "GROUP_PRICING_MODE_AVERAGE_ROUND_UP") {
      // An integer ceiling division: the exact quotient, plus one when there is a remainder.
      const remainder = sum % prices.length;
      const quotient = (sum - remainder) / prices.length;
      return remainder > 0 ? quotient + 1 : quotient;
    }
    return sum;
  }

  // Whether a line can be sent as it stands: its dish and every option it chose are on the menu
  // and available. The store's till may have sold one out since it was added (ADR-0316).
  function lineAvailable(line) {
    const base = itemById(line.menu_item_id);
    if (!base?.available) return false;
    const options = rulesOf(base).flatMap(({ rule }) => rule.options);
    return line.modifier_menu_item_ids.every((id) => {
      const option = options.find((each) => each.menu_item_id === id);
      return option ? option.available !== false && Boolean(itemById(id)?.available) : Boolean(itemById(id)?.available);
    });
  }

  function nameOf(id) {
    return itemById(id)?.name ?? known.get(id) ?? t("guest.unavailable_item");
  }

  // An estimate in integer minor units; the store prices the order itself.
  function lineTotal(line) {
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

  // A reference for an order, which makes a repeated send the same order. A browser without
  // `crypto.randomUUID` (an older one, or a page not served over HTTPS) still gets a random one.
  function newReference() {
    if (typeof window.crypto?.randomUUID === "function") return window.crypto.randomUUID();
    const bytes = new Uint8Array(16);
    if (typeof window.crypto?.getRandomValues === "function") window.crypto.getRandomValues(bytes);
    else for (let at = 0; at < bytes.length; at += 1) bytes[at] = Math.floor(Math.random() * 256);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  }

  function saveCart() {
    try {
      window.sessionStorage.setItem(`cart:${token}`, JSON.stringify({ cart, reference, followed }));
    } catch {
      // A browser that keeps nothing keeps the order in this page alone.
    }
  }

  function loadCart() {
    try {
      const saved = JSON.parse(window.sessionStorage.getItem(`cart:${token}`) || "null");
      if (saved && Array.isArray(saved.cart)) {
        // A line whose dish has left the menu stays, marked, until the guest takes it off.
        cart = saved.cart
          .filter((line) => typeof line.menu_item_id === "string" && Number.isInteger(line.quantity))
          .filter((line) => line.quantity >= 1 && line.quantity <= limit("max_line_quantity"))
          .filter((line) => Array.isArray(line.modifier_menu_item_ids))
          .slice(0, limit("max_lines"));
        reference = typeof saved.reference === "string" ? saved.reference : null;
        followed = typeof saved.followed === "string" ? saved.followed : null;
      }
    } catch {
      cart = [];
    }
  }

  function add(item, modifiers) {
    const key = JSON.stringify([item.menu_item_id, [...modifiers].sort()]);
    const same = cart.find((line) => JSON.stringify([line.menu_item_id, [...line.modifier_menu_item_ids].sort()]) === key);
    if (same) same.quantity = Math.min(limit("max_line_quantity"), same.quantity + 1);
    else if (cart.length < limit("max_lines")) cart.push({ menu_item_id: item.menu_item_id, quantity: 1, modifier_menu_item_ids: modifiers });
    notice = null;
    saveCart();
    render();
  }

  function choices(item, row) {
    for (const open of app.querySelectorAll(".choices")) open.remove();
    const pairs = rulesOf(item);
    if (pairs.length === 0) return add(item, []);
    const picked = new Set();
    const confirm = el("button", { class: "primary", text: t("guest.add") });
    const offered = (rule) => rule.options.filter((option) => option.available !== false && itemById(option.menu_item_id)?.available);
    const count = (rule) => rule.options.filter((option) => picked.has(option.menu_item_id)).length;
    const valid = () => pairs.every(({ rule }) => count(rule) >= rule.min_select && count(rule) <= rule.max_select);
    const refresh = [];
    const sets = pairs.map(({ rule, group }, index) => {
      // Exactly one to choose is a radio group; otherwise boxes, and the unchosen ones rest once the
      // group has as many as it takes, so a guest cannot choose one too many.
      const single = rule.min_select === 1 && rule.max_select === 1;
      const boxes = offered(rule).map((option) => {
        const member = itemById(option.menu_item_id);
        const box = el("input", single ? { type: "radio", name: `choice-${index}` } : { type: "checkbox" });
        if (option.preselected && count(rule) < rule.max_select) {
          box.checked = true;
          picked.add(option.menu_item_id);
        }
        box.addEventListener("change", () => {
          if (single) for (const other of rule.options) picked.delete(other.menu_item_id);
          if (box.checked) picked.add(option.menu_item_id);
          else picked.delete(option.menu_item_id);
          for (const update of refresh) update();
        });
        const extra = option.price.amount_minor > 0 ? ` +${price(option.price)}` : "";
        return { box, option, label: el("label", {}, [box, el("span", { text: `${member.name}${extra}` })]) };
      });
      refresh.push(() => {
        if (single) return;
        const full = count(rule) >= rule.max_select;
        for (const { box } of boxes) box.disabled = full && !box.checked;
      });
      return el("fieldset", {}, [
        el("legend", { text: `${group.name} · ${t("guest.choices_count", { min: rule.min_select, max: rule.max_select })}` }),
        ...boxes.map((entry) => entry.label),
      ]);
    });
    refresh.push(() => {
      confirm.disabled = !valid();
    });
    for (const update of refresh) update();
    confirm.addEventListener("click", () => add(item, [...picked]));
    row.after(el("div", { class: "choices" }, [...sets, confirm]));
  }

  // Where the order this tab sent stands, in words; nothing until the first answer.
  function statusLines() {
    if (!followed) return [];
    if (!standing) return [el("p", { class: "muted", role: "status", text: t("guest.status_checking") })];
    const words = {
      GUEST_ORDER_STAGE_RECEIVED: "guest.status_received",
      GUEST_ORDER_STAGE_ACCEPTED: "guest.status_accepted",
      GUEST_ORDER_STAGE_SENT_TO_KITCHEN: "guest.status_sent",
      GUEST_ORDER_STAGE_REFUSED: "guest.status_refused",
    };
    const lines = [el("p", { class: standing.stage === "GUEST_ORDER_STAGE_REFUSED" ? "status error" : "status", role: "status", text: t(words[standing.stage] || "guest.status_checking") })];
    if (typeof standing.reason === "string" && standing.reason) {
      lines.push(el("p", { class: "muted", text: t("guest.status_reason", { reason: standing.reason }) }));
    } else if (standing.refusal) {
      lines.push(el("p", { class: "muted", text: t(SEND_REFUSALS[standing.refusal] || "guest.error") }));
    }
    return lines;
  }

  // The page after a send, and while it follows the order.
  function showSent() {
    show(
      ...statusLines(),
      el("p", { class: "muted", text: t("guest.pay_at_counter") }),
      el("button", { class: "primary", text: t("guest.order_more"), onClick: render }),
    );
  }

  function stopFollowing() {
    follower?.close();
    follower = null;
    window.clearTimeout(pollTimer);
  }

  // The table token rides a request header, which no proxy log or history keeps (ADR-0324
  // decision 5). The stream keeps it in the query: `EventSource` cannot send a header.
  const tokenHeaders = () => ({ "pos-table-token": token });

  function statusQuery(withToken) {
    const query = new URLSearchParams({ reference: followed, lang: menuLanguage });
    if (withToken) query.set("table_token", token);
    return query;
  }

  // A new answer: draw it where the guest is, and stop once it can no longer change.
  function took(next) {
    if (!next || typeof next.stage !== "string") return;
    standing = next;
    if (standing.ended) stopFollowing();
    if (sending) return;
    if (app.querySelector("h1")) {
      if (!app.querySelector(".choices")) render();
    } else {
      showSent();
    }
  }

  // Reads the status every `poll_secs`: where the browser has no stream, where the cloud is at its
  // bound of streams, and after a stream ends or drops.
  async function poll() {
    window.clearTimeout(pollTimer);
    if (!followed) return;
    const response = await fetch(`/v1/qr/order_status?${statusQuery(false)}`, { cache: "no-store", headers: tokenHeaders() }).catch(() => null);
    if (response?.status === 404) {
      followed = null;
      standing = null;
      saveCart();
      return;
    }
    if (response?.ok) took(await response.json().catch(() => null));
    if (standing?.ended) return;
    const seconds = Number.isInteger(standing?.poll_secs) && standing.poll_secs > 0 ? standing.poll_secs : 5;
    pollTimer = window.setTimeout(poll, seconds * 1000);
  }

  // Follows `followed`: a stream where the browser has one, else reads; a stream that fails or is
  // closed falls back to reads rather than reconnecting.
  function follow() {
    stopFollowing();
    if (!followed) return;
    if (typeof window.EventSource !== "function") return poll();
    const stream = new window.EventSource(`/v1/qr/order_status/stream?${statusQuery(true)}`);
    follower = stream;
    stream.addEventListener("status", (event) => {
      try {
        took(JSON.parse(event.data));
      } catch {
        // A malformed event is skipped; the next one, or a read, answers.
      }
    });
    stream.addEventListener("error", () => {
      stream.close();
      if (follower === stream) follower = null;
      if (!standing?.ended) poll();
    });
  }

  function render() {
    // An item the menu carries only as an option (a combo's dish) is chosen under the item that
    // offers it, never ordered alone, and so is a modifier such as a topping. A dish a combo's slot
    // offers that is also sold on its own is listed as well (ADR-0291).
    const modifiers = new Set(
      menu.items
        .filter((item) => !item.combo)
        .flatMap((item) => item.modifier_group_ids)
        .flatMap((id) => menu.modifier_groups.find((group) => group.modifier_group_id === id)?.member_menu_item_ids ?? []),
    );
    const items = menu.items.filter((item) => item.standalone !== false && !modifiers.has(item.menu_item_id));
    const languages = el("div", { class: "lang" }, menu.languages.map((language) =>
      // The menu answers in the language asked for, such as `en-US`, and offers bare ones, such as
      // `en`: the button of the language the menu is in is the pressed one either way.
      el("button", { text: languageName(language), lang: language, focusKey: `lang:${language}`, "aria-pressed": String(language === menu.language.split("-")[0] || language === menu.language), onClick: () => load(language) }),
    ));
    const list = items.map((item) => {
      const row = el("div", { class: "item", "aria-disabled": String(!item.available) }, [
        el("span", { text: item.name }),
        el("span", { class: "muted", text: item.available ? price(item.unit_price) : t("guest.sold_out") }),
      ]);
      const button = el("button", { text: t("guest.add"), focusKey: `add:${item.menu_item_id}`, "aria-label": `${t("guest.add")}: ${item.name}`, onClick: () => choices(item, row) });
      button.disabled = !item.available || cart.length >= limit("max_lines");
      row.appendChild(button);
      return row;
    });
    const lines = cart.map((line, index) => {
      const name = nameOf(line.menu_item_id);
      const names = [name, ...line.modifier_menu_item_ids.map(nameOf)].join(" + ");
      const gone = !lineAvailable(line);
      const fewer = el("button", { text: "−", focusKey: `fewer:${index}`, "aria-label": t("guest.decrease", { name }), onClick: () => {
        line.quantity -= 1;
        if (line.quantity < 1) cart.splice(index, 1);
        notice = null;
        saveCart();
        render();
      } });
      const more = el("button", { text: "+", focusKey: `more:${index}`, "aria-label": t("guest.increase", { name }), onClick: () => {
        line.quantity = Math.min(limit("max_line_quantity"), line.quantity + 1);
        notice = null;
        saveCart();
        render();
      } });
      more.disabled = gone || line.quantity >= limit("max_line_quantity");
      const label = gone ? `${line.quantity} × ${names} — ${t("guest.sold_out")}` : `${line.quantity} × ${names}`;
      return el("div", { class: gone ? "line gone" : "line" }, [el("span", { text: label }), el("span", {}, [fewer, more])]);
    });
    // `null` stands for a part not shown, and is left out: `replaceChildren` would draw it as text.
    show(...[
      languages,
      ...statusLines(),
      el("h1", { text: t("guest.menu") }),
      // Sending stays possible while the menu may be stale: the store checks the order.
      stale() ? el("p", { class: "muted stale", role: "status", text: t("guest.menu_stale") }) : null,
      ...(list.length ? list : [el("p", { class: "muted", text: t("guest.menu_empty") })]),
      el("h2", { id: "cart", text: t("guest.cart") }),
      ...(lines.length ? lines : [el("p", { class: "muted", text: t("guest.cart_empty") })]),
      cart.length >= limit("max_lines") ? el("p", { class: "muted", text: t("guest.cart_full") }) : null,
      el("p", { class: "muted", text: `${t("guest.total_note")} ${t("guest.pay_at_counter")}` }),
      bar(),
    ].filter((node) => node !== null));
  }

  // The bar pinned to the bottom of the screen: what went wrong, right above Send; how many dishes
  // the order holds, which takes the guest to it; the estimated total; and Send.
  function bar() {
    const blocked = cart.some((line) => !lineAvailable(line));
    const count = cart.reduce((sum, line) => sum + line.quantity, 0);
    const total = cart.reduce((sum, line) => sum + lineTotal(line), 0);
    const currency = menu.items[0]?.unit_price.currency_code;
    const send = el("button", { class: "primary", focusKey: "send", text: sending ? t("guest.sending") : t("guest.send"), onClick: submit });
    send.disabled = sending || cart.length === 0 || blocked;
    const toCart = el("button", { class: "count", focusKey: "count", "aria-live": "polite", text: t("guest.cart_count", { count }),
      onClick: () => document.getElementById("cart")?.scrollIntoView({ block: "start" }) });
    const said = notice ? el("p", { class: "error", role: "alert", text: t(notice.key, notice.values) })
      : blocked ? el("p", { class: "error", role: "status", text: t("guest.cart_sold_out") }) : null;
    return el("div", { class: "bar" }, [
      said ? el("div", { class: "notice" }, [said]) : null,
      el("div", {}, [
        toCart,
        el("span", { class: "total", text: currency ? `${t("guest.estimated_total")}: ${price({ currency_code: currency, amount_minor: total })}` : "" }),
        send,
      ]),
    ]);
  }

  // Names joined as the page's language joins a list ("A, B and C").
  function listOf(names) {
    try {
      return new Intl.ListFormat(uiLanguage, { type: "conjunction" }).format(names);
    } catch {
      return names.join(", ");
    }
  }

  // After a refused send has read the menu again, the line it now shows as sold out names what the
  // store refused; otherwise the refusal's own words stand.
  function noticeOf(key) {
    const gone = cart.filter((line) => !lineAvailable(line)).map((line) => nameOf(line.menu_item_id));
    return key === "guest.not_now" && gone.length > 0 ? { key: "guest.refused_item", values: { name: listOf(gone) } } : { key };
  }

  const REFUSALS = {
    PERMISSION_DENIED: "guest.no_table",
    NOT_FOUND: "guest.no_ordering",
    UNAVAILABLE: "guest.offline",
    FAILED_PRECONDITION: "guest.closed",
    RESOURCE_EXHAUSTED: "guest.too_many",
    INVALID_ARGUMENT: "guest.invalid",
  };

  // An order the store refuses as `FAILED_PRECONDITION` is most often a dish the kitchen has just
  // run out of, which the menu read cannot know yet; the same status also says the store has just
  // closed. On a send, the page says both rather than telling a guest at an open restaurant that
  // it is closed.
  const SEND_REFUSALS = { ...REFUSALS, FAILED_PRECONDITION: "guest.not_now" };

  async function refusalOf(response, refusals = REFUSALS) {
    try {
      const body = await response.json();
      return refusals[body?.error?.status] || "guest.error";
    } catch {
      return "guest.error";
    }
  }

  async function submit() {
    if (sending || cart.length === 0) return;
    sending = true;
    reference = reference || newReference();
    notice = null;
    saveCart();
    render();
    try {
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
      });
      sending = false;
      if (!response.ok) {
        const key = await refusalOf(response, SEND_REFUSALS);
        // A dish the till ran out of since the last read is the likely cause: read again, so the
        // order shows which line it was.
        if (key === "guest.not_now") await refresh();
        notice = noticeOf(key);
        render();
        return;
      }
      followed = reference;
      standing = null;
      cart = [];
      reference = null;
      saveCart();
      show(
        el("p", { role: "status", text: t("guest.sent") }),
        el("p", { class: "muted", text: t("guest.pay_at_counter") }),
        el("button", { class: "primary", text: t("guest.order_more"), onClick: render }),
      );
      follow();
    } catch {
      sending = false;
      notice = { key: "guest.offline" };
      render();
    }
  }

  // The menu as the cloud answers it now. The browser keeps the last answer and its tag, so an
  // unchanged menu costs a `304` with no body (ADR-0316 decision 3).
  async function fetchMenu() {
    const query = new URLSearchParams({ lang: menuLanguage });
    return fetch(`/v1/qr/menu?${query}`, { headers: tokenHeaders() }).catch(() => null);
  }

  function take(next) {
    menu = next;
    for (const item of menu.items) known.set(item.menu_item_id, item.name);
  }

  // After three failed re-reads in a row the menu says it may be out of date (ADR-0324 decision 6).
  const stale = () => failures >= 3;

  function redraw() {
    if (!sending && !app.querySelector(".choices") && app.querySelector("h1")) render();
  }

  // How long to wait before the next re-read after the n-th failure in a row: `refresh_secs × 2ⁿ`,
  // at most 120 s, with ±10% jitter so a fleet of phones does not return in step after an outage,
  // and never sooner than a `429`'s `Retry-After` asks.
  function backoff(response) {
    const wait = Math.min(menu.refresh_secs * 2 ** failures, 120) * (0.9 + Math.random() * 0.2);
    const asked = Number(response?.status === 429 ? response.headers.get("retry-after") : NaN);
    return Number.isFinite(asked) && asked > wait ? asked : wait;
  }

  // Reads the menu again while the guest is on the page: a dish sold out at the till greys out,
  // or leaves the menu, without a reload. An open choice is not redrawn under the guest's thumb.
  async function refresh() {
    if (reading) return;
    reading = true;
    window.clearTimeout(refreshTimer);
    const response = await fetchMenu();
    reading = false;
    if (!response || response.status >= 500 || response.status === 429) {
      const wasStale = stale();
      failures += 1;
      if (stale() !== wasStale) redraw();
      return schedule(backoff(response));
    }
    const wasStale = stale();
    failures = 0;
    const next = response.ok ? await response.json().catch(() => null) : null;
    if (next && JSON.stringify(next) !== JSON.stringify(menu)) {
      take(next);
      redraw();
    } else if (wasStale) {
      redraw();
    }
    schedule();
  }

  // The next re-read, after `seconds` or the menu's `refresh_secs`. `0` keeps ADR-0316's meaning:
  // no timer, only the re-reads on becoming visible and after a refused send. A timer that comes
  // due while the page is hidden waits for it to be shown again.
  function schedule(seconds) {
    window.clearTimeout(refreshTimer);
    const every = Number.isInteger(menu?.refresh_secs) ? menu.refresh_secs : 0;
    if (every > 0) refreshTimer = window.setTimeout(() => {
      if (document.visibilityState === "visible") refresh();
    }, (seconds ?? every) * 1000);
  }

  async function load(language) {
    menuLanguage = language;
    // The page's own words follow the menu's language where the page has them.
    const base = language.split("-")[0];
    if (LANGUAGES.includes(base) && base !== uiLanguage) await loadStrings(base);
    const response = await fetchMenu();
    if (!response) return message("guest.offline", true);
    if (!response.ok) return message(await refusalOf(response), true);
    take(await response.json());
    loadCart();
    render();
    schedule();
    if (followed && !follower && !standing?.ended) follow();
  }

  async function start() {
    // Shown again: read at once, whatever the backoff.
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible" && menu) refresh();
    });
    await loadStrings(uiLanguage);
    if (!token) return message("guest.no_table", true);
    message("guest.loading", false);
    await load(menuLanguage);
  }

  start();
})();
