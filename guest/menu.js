// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The menu region (ADR-0324 decision 1): the list is rebuilt only when the menu answer changed, never
// under an open choice; an order change updates each dish's count and Add in place.
// A menu the cloud drew stays until the table's read, and the same menu is adopted (ADR-0330).

import { add } from "./cart.js";
import { get, watch } from "./store.js";
import { el, flash, itemById, land, limit, own, paint, price, rulesOf, t } from "./ui.js";

// The dishes ordered on their own: not a combo-only dish nor a modifier, unless also sold alone (ADR-0291).
function orderable(menu) {
  const modifiers = new Set(
    menu.items
      .filter((item) => !item.combo)
      .flatMap((item) => item.modifier_group_ids)
      .flatMap((id) => menu.modifier_groups.find((group) => group.modifier_group_id === id)?.member_menu_item_ids ?? []),
  );
  return menu.items.filter((item) => item.standalone !== false && !modifiers.has(item.menu_item_id));
}

// An item's choices, opened under its row; one with none is added at once.
function choices(region, item, row, done) {
  for (const open of region.querySelectorAll(".choices")) open.remove();
  const pairs = rulesOf(item);
  if (pairs.length === 0) return add(item, []);
  const picked = new Set();
  const confirm = el("button", { class: "primary", text: t("guest.add") });
  // Focus goes back to the dish's Add, first, so a rebuild keeps it there.
  const close = () => {
    row.lastChild.focus();
    panel.remove();
    done();
  };
  const offered = (rule) => rule.options.filter((option) => option.available !== false && itemById(option.menu_item_id)?.available);
  const count = (rule) => rule.options.filter((option) => picked.has(option.menu_item_id)).length;
  const valid = () => pairs.every(({ rule }) => count(rule) >= rule.min_select && count(rule) <= rule.max_select);
  const refresh = [];
  const sets = pairs.map(({ rule, group }, index) => {
    // One to choose is a radio group; boxes rest once a group has as many as it takes.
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
      return { box, label: el("label", {}, [box, el("span", { ...own(), text: `${member.name}${extra}` })]) };
    });
    refresh.push(() => {
      if (single) return;
      const full = count(rule) >= rule.max_select;
      for (const { box } of boxes) box.disabled = full && !box.checked;
    });
    return el("fieldset", {}, [
      el("legend", {}, [
        el("span", { ...own(), text: group.name }),
        el("span", { text: ` · ${t("guest.choices_count", { min: rule.min_select, max: rule.max_select })}` }),
      ]),
      ...boxes.map((entry) => entry.label),
    ]);
  });
  refresh.push(() => {
    confirm.disabled = !valid();
  });
  for (const update of refresh) update();
  const panel = el("div", { class: "choices" }, [...sets, confirm]);
  confirm.addEventListener("click", () => {
    add(item, [...picked]);
    close();
  });
  panel.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    event.stopPropagation();
    close();
  });
  row.after(panel);
  panel.querySelector("input:enabled,button")?.focus();
}

// Each category holding a dish (ADR-0328), then the dishes under none.
function grouped(menu) {
  const dishes = orderable(menu);
  const groups = (menu.categories || []).map((category) => [category, dishes.filter((item) => item.display_category_id === category.display_category_id)]);
  const shown = groups.filter(([, items]) => items.length);
  const placed = new Set(shown.map(([category]) => category.display_category_id));
  return [...shown, [null, dishes.filter((item) => !placed.has(item.display_category_id))]];
}

export function mountMenu(region) {
  let drawn = region.dataset.menuTag;
  let adopted;
  let rows = new Map();
  let dirty = false;
  let query = "";
  let none = null;

  // Rows whose name lacks the query are hidden; while searching, the list drops its headings.
  const search = () => {
    const words = query.trim().toLocaleLowerCase();
    let any = false;
    for (const { item, row } of rows.values()) {
      row.hidden = !item.name.toLocaleLowerCase().includes(words);
      any ||= !row.hidden;
    }
    for (const heading of region.querySelectorAll("h2")) heading.hidden = words !== "";
    if (none) none.hidden = any;
  };
  const stale = () => el("p", { class: "muted stale", role: "status", text: t("guest.menu_stale") });
  let notice = null;

  const counts = () => {
    const cart = get("cart");
    const full = cart.length >= limit("max_lines");
    for (const [id, entry] of rows) {
      const { item, button, count, row } = entry;
      const n = cart.filter((line) => line.menu_item_id === id).reduce((sum, line) => sum + line.quantity, 0);
      if (n > entry.n) flash(row);
      entry.n = n;
      count.textContent = n > 0 ? t("guest.in_order", { count: n }) : "";
      button.disabled = !item.available || full;
    }
  };

  // After three failed re-reads: "may be out of date"; sending stays possible (ADR-0324 decision 6).
  const staleness = () => {
    const heading = region.querySelector("h1");
    if (get("failures") >= 3 && heading && !notice?.isConnected) heading.after((notice = stale()));
    else if (get("failures") < 3) notice?.remove();
  };

  const build = () => {
    const menu = get("menu");
    if (adopted === menu) return;
    if (region.querySelector(".choices")) {
      dirty = true;
      return;
    }
    dirty = false;
    rows = new Map();
    if (!menu) {
      const phase = get("phase");
      if (drawn && (!phase.error || phase.retry)) return;
      const said = el("p", { class: phase.error ? "error" : "muted", role: phase.error ? "alert" : "status", text: t(phase.key) });
      return paint(region, get("uiReady") ? [said] : []);
    }
    const adopt = drawn === get("menuTag");
    drawn = undefined;
    adopted = adopt && menu;
    const rowOf = (item) => {
      let row = adopt && region.querySelector(`[data-menu-item-id="${item.menu_item_id}"]`);
      if (!row) {
        row = el("div", { class: "item", "aria-disabled": String(!item.available) }, [
          el("span", { ...own(), text: item.name }),
          el("span", { class: "muted" }),
          el("span", { class: "muted", text: item.available ? price(item.unit_price) : t("guest.sold_out") }),
          el("button", { text: t("guest.add"), focusKey: `add:${item.menu_item_id}`, "aria-label": `${t("guest.add")}: ${item.name}` }),
        ]);
      }
      const button = row.lastChild;
      button.addEventListener("click", () => choices(region, item, row, () => dirty && build()));
      rows.set(item.menu_item_id, { item, button, count: row.children[1], row, n: Infinity });
      return row;
    };
    const groups = grouped(menu);
    const list = groups.flatMap(([category, items]) => [
      category ? el("h2", { ...own(), id: `c-${category.display_category_id}`, text: category.name }) : null,
      ...items.map(rowOf),
    ]);
    const field = (adopt && region.querySelector("input")) || el("input", { type: "search", focusKey: "search", "aria-label": t("guest.search"), placeholder: t("guest.search") });
    if (!adopt) field.value = query;
    field.addEventListener("input", () => {
      query = field.value;
      search();
    });
    const chips = groups.flatMap(([category]) => category ? [el("a", { ...own(), focusKey: `c:${category.display_category_id}`, href: `#c-${category.display_category_id}`, text: category.name })] : []);
    none = adopt ? region.lastChild : el("p", { class: "muted", role: "status", text: t("guest.no_match") });
    if (!adopt) paint(region, [
      el("h1", { text: t("guest.menu") }),
      rows.size ? el("div", { class: "find" }, [field, chips.length ? el("nav", { "aria-label": t("guest.menu") }, chips) : null]) : null,
      ...(rows.size ? [...list, none] : [el("p", { class: "muted", text: t("guest.menu_empty") })]),
    ]);
    query = field.value;
    search();
    notice = null;
    staleness();
    counts();
  };

  watch(["menu", "phase", "uiReady", "strings"], build);
  watch(["cart"], counts);
  watch(["failures"], staleness);
  watch(["view"], () => {
    const back = region.hidden;
    region.hidden = get("view") === "sent";
    if (back && !region.hidden) land(region);
  });
}
