// The two searchable pickers, and the click that used to cost fifteen choices.
//
// `MultiSelectField` was a `<select multiple>`, and a native multi-select treats a plain click as
// "select only this" — adding is Ctrl/Cmd-click, which nothing on screen said. An operator building
// a modifier group of sixteen toppings lost the first fifteen on the sixteenth click, silently,
// with no undo. That is the behaviour pinned first below, because it is the one a refactor could
// quietly reintroduce by reaching for `selectedOptions` again.
//
// The rest is the property that made both controls worth writing: **a list you can type into.**
// Both were fed the tenant's whole item master, and a native select's only search is type-ahead on
// the first character — which, for a catalogue of Vietnamese names, is not a search.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ComboboxField, MultiComboboxField } from "../src/components/ui";

// Deliberately non-ASCII and deliberately sharing prefixes: the collation and the substring match
// are the two things a picker over this catalogue has to get right.
const ITEMS = [
  { value: "i1", label: "Bánh mì thịt nguội" },
  { value: "i2", label: "Bún bò Huế" },
  { value: "i3", label: "Margherita" },
  // The bilingual case (ADR-0074): the label is the fallback name the catalogue was authored
  // under, and the operator at the console is typing the other one.
  { value: "i4", label: "Marinara", keywords: ["Sốt cà chua tỏi"] },
];

const LABELS = {
  searchLabel: "Search items",
  emptyLabel: "Nothing matches that search",
  removeLabel: "Remove from the selection",
};

afterEach(cleanup);

describe("the single-choice picker", () => {
  function mount(initial = "") {
    const [value, setValue] = createSignal(initial);
    const onChange = vi.fn((next: string) => setValue(next));
    render(() => (
      <ComboboxField
        label="Item"
        value={value()}
        options={ITEMS}
        onChange={onChange}
        placeholder="Choose an item"
        searchLabel={LABELS.searchLabel}
        emptyLabel={LABELS.emptyLabel}
      />
    ));
    return { onChange, value };
  }

  const trigger = () => screen.getByRole("button", { name: /^Item / });

  it("reads as the placeholder until something is chosen, then as the choice", () => {
    mount("i3");
    expect(trigger().textContent).toBe("Margherita");
    // What is drawn on it is in its name too: a screen reader says it, and a voice control presses it.
    expect(screen.getByRole("button", { name: "Item Margherita" })).toBe(trigger());
  });

  it("issues no list until it is opened, so a form of ten pickers renders ten buttons", () => {
    // The reason this is not a styling detail: the old control rendered every option into the DOM
    // on every render, for every picker on the screen, whether or not anyone opened one.
    mount();
    expect(screen.queryByRole("listbox")).toBeNull();
    fireEvent.click(trigger());
    expect(screen.getAllByRole("option")).toHaveLength(ITEMS.length);
  });

  it("filters on a fragment from the middle of a name, which type-ahead cannot do", () => {
    mount();
    fireEvent.click(trigger());
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "bò" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Bún bò Huế"]);
  });

  it("finds an item by a name in another locale, which is how half this catalogue is typed", () => {
    // A tenant authors items in English and its staff search in Vietnamese, or the reverse. The
    // per-locale names are already on the wire with every item, so the local filter can answer
    // this without a round-trip — and a filter that only saw `name` would return nothing at all.
    mount();
    fireEvent.click(trigger());
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "cà chua" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Marinara"]);
  });

  it("folds a query typed in capitals, for a label and for a keyword", () => {
    // The query is folded once per keystroke, outside the per-option match; a query typed in
    // capitals must still meet a label and a keyword folded the same way.
    mount();
    fireEvent.click(trigger());
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "BÚN BÒ" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Bún bò Huế"]);
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "CÀ CHUA" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Marinara"]);
  });

  it("says so rather than showing an empty box when nothing matches", () => {
    mount();
    fireEvent.click(trigger());
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "phở" } });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(screen.getByText(LABELS.emptyLabel)).toBeTruthy();
  });

  it("chooses, closes, and forgets the query", () => {
    const { onChange } = mount();
    fireEvent.click(trigger());
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "mari" } });
    fireEvent.click(screen.getByRole("option", { name: "Marinara" }));
    expect(onChange).toHaveBeenCalledWith("i4");
    expect(screen.queryByRole("listbox")).toBeNull();
    // Re-opening starts clean: a stale query is a picker that appears to have lost most of the
    // catalogue.
    fireEvent.click(trigger());
    expect(screen.getAllByRole("option")).toHaveLength(ITEMS.length);
  });

  it("closes on a press outside, and forgets the query with it", async () => {
    // The behaviour `useClickOutside` carries, pinned at the site it was written for before three
    // more sites started sharing it. It had no test of its own: the picker closing on an outside
    // press is what makes it behave like the `<select>` it replaced, and a refactor could drop it
    // without a single assertion noticing.
    mount();
    fireEvent.click(trigger());
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "mari" } });

    fireEvent.pointerDown(document.body);

    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    // And the query goes with it, the same as choosing does — `close()` is one function.
    fireEvent.click(trigger());
    expect(screen.getAllByRole("option")).toHaveLength(ITEMS.length);
  });

  it("takes the keyboard: down to the second row, Enter to choose it, and scrolls active item into view", () => {
    const { onChange } = mount();
    fireEvent.click(trigger());
    const search = screen.getByRole("combobox");
    const options = screen.getAllByRole("option");
    const scrollSpy = vi.fn();
    if (options[1]) {
      options[1].scrollIntoView = scrollSpy;
    }

    expect(search.getAttribute("aria-activedescendant")).toBe(options[0]?.id);

    fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(scrollSpy).toHaveBeenCalledWith({ block: "nearest" });
    expect(search.getAttribute("aria-activedescendant")).toBe(options[1]?.id);

    fireEvent.keyDown(search, { key: "Enter" });
    expect(onChange).toHaveBeenCalledWith("i2");
  });

  it("restores focus to the trigger button when closed with Escape or Enter", () => {
    mount();
    const btn = trigger();
    fireEvent.click(btn);
    const search = screen.getByRole("combobox");

    fireEvent.keyDown(search, { key: "Escape" });
    expect(document.activeElement).toBe(btn);

    fireEvent.click(btn);
    const search2 = screen.getByRole("combobox");
    fireEvent.keyDown(search2, { key: "Enter" });
    expect(document.activeElement).toBe(btn);
  });

  it("hands filtering to the caller when the list is served, and filters nothing itself", () => {
    // A paged endpoint has already applied the query. Filtering the returned page again would hide
    // rows the server chose to return, and the list would disagree with the count beside it.
    const onSearch = vi.fn();
    render(() => (
      <ComboboxField
        label="Served"
        value=""
        options={ITEMS}
        onChange={vi.fn()}
        placeholder="Choose an item"
        searchLabel={LABELS.searchLabel}
        emptyLabel={LABELS.emptyLabel}
        onSearch={onSearch}
      />
    ));
    fireEvent.click(screen.getByRole("button", { name: /^Served / }));
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "phở" } });
    expect(onSearch).toHaveBeenCalledWith("phở");
    expect(screen.getAllByRole("option")).toHaveLength(ITEMS.length);
  });
});

// The kit's accessibility checklist (ADR-0320): the six cases the Kobalte spike ran against both
// controls. Each is something a keyboard, screen-reader or touch user does.
describe("the single-choice picker's accessibility checklist", () => {
  function mount(extra: { open?: () => boolean; onOpenChange?: (open: boolean) => void } = {}) {
    const [value, setValue] = createSignal("");
    const onChange = vi.fn((next: string) => setValue(next));
    render(() => (
      <ComboboxField
        label="Item"
        value={value()}
        options={ITEMS}
        onChange={onChange}
        placeholder="Choose an item"
        searchLabel={LABELS.searchLabel}
        emptyLabel={LABELS.emptyLabel}
        open={extra.open?.()}
        onOpenChange={extra.onOpenChange}
      />
    ));
    return { onChange };
  }
  const trigger = () => screen.getByRole("button", { name: /^Item / });
  const search = () => screen.getByRole("combobox", { name: LABELS.searchLabel });

  it("1. names every part and gives each option a finger-sized row", () => {
    mount();
    expect(trigger().getAttribute("aria-haspopup")).toBe("listbox");
    expect(trigger().getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(trigger());
    expect(trigger().getAttribute("aria-expanded")).toBe("true");
    expect(search().getAttribute("aria-controls")).toBe(screen.getByRole("listbox").id);
    expect(screen.getByRole("listbox", { name: "Item" })).toBeTruthy();
    // 48 px from the touch token, not a literal: jsdom has no layout, so the class is the check.
    for (const option of screen.getAllByRole("option")) {
      expect(option.classList.contains("min-h-touch")).toBe(true);
    }
  });

  it("2. opens on ArrowDown and moves with arrows, Home and End, then chooses on Enter", async () => {
    const { onChange } = mount();
    fireEvent.keyDown(trigger(), { key: "ArrowDown" });
    const options = screen.getAllByRole("option");
    await waitFor(() => expect(document.activeElement).toBe(search()));
    const activeId = () => search().getAttribute("aria-activedescendant");
    fireEvent.keyDown(search(), { key: "End" });
    expect(activeId()).toBe(options[3]?.id);
    fireEvent.keyDown(search(), { key: "ArrowDown" });
    expect(activeId()).toBe(options[3]?.id);
    fireEvent.keyDown(search(), { key: "Home" });
    expect(activeId()).toBe(options[0]?.id);
    fireEvent.keyDown(search(), { key: "ArrowDown" });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect(onChange).toHaveBeenCalledWith("i2");
    expect(document.activeElement).toBe(trigger());
  });

  it("3. filters on a fragment or a keyword and says politely how many rows match, or none", () => {
    mount();
    fireEvent.click(trigger());
    const status = screen.getByRole("status");
    expect(status.getAttribute("aria-live")).toBe("polite");
    expect(status.textContent).toBe("4 results");
    fireEvent.input(search(), { target: { value: "cà chua" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Marinara"]);
    expect(status.textContent).toBe("1 result");
    fireEvent.input(search(), { target: { value: "phở" } });
    expect(screen.getByRole("status").textContent).toBe(LABELS.emptyLabel);
  });

  it("4. closes on Escape or Tab and leaves focus on the trigger", () => {
    const { onChange } = mount();
    fireEvent.click(trigger());
    fireEvent.keyDown(search(), { key: "Escape" });
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(document.activeElement).toBe(trigger());
    fireEvent.click(trigger());
    fireEvent.keyDown(search(), { key: "Tab" });
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(document.activeElement).toBe(trigger());
    expect(onChange).not.toHaveBeenCalled();
  });

  it("5. hands focus back to the trigger after a touch choice, not to the page", () => {
    const { onChange } = mount();
    fireEvent.click(trigger());
    const option = screen.getByRole("option", { name: "Margherita" });
    fireEvent.pointerDown(option, { pointerType: "touch" });
    fireEvent.click(option);
    expect(onChange).toHaveBeenCalledWith("i3");
    expect(document.activeElement).toBe(trigger());
  });

  it("6. reports every open and close to a caller that controls it, and obeys `open`", () => {
    const [open, setOpen] = createSignal(false);
    const onOpenChange = vi.fn((next: boolean) => setOpen(next));
    mount({ open, onOpenChange });
    fireEvent.click(trigger());
    expect(onOpenChange).toHaveBeenLastCalledWith(true);
    fireEvent.input(search(), { target: { value: "mari" } });
    fireEvent.keyDown(search(), { key: "Escape" });
    expect(onOpenChange).toHaveBeenLastCalledWith(false);
    // The caller opens it on its own; the query from the last opening is gone.
    setOpen(true);
    expect(screen.getAllByRole("option")).toHaveLength(ITEMS.length);
    setOpen(false);
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(onOpenChange).toHaveBeenCalledTimes(2);
  });
});

describe("the multi-choice picker", () => {
  function mount(initial: string[] = []) {
    const [values, setValues] = createSignal<readonly string[]>(initial);
    const onChange = vi.fn((next: string[]) => setValues(next));
    render(() => (
      <MultiComboboxField
        label="Members"
        values={values()}
        options={ITEMS}
        onChange={onChange}
        searchLabel={LABELS.searchLabel}
        emptyLabel={LABELS.emptyLabel}
        removeLabel={LABELS.removeLabel}
      />
    ));
    // The list opens from its trigger, as the single picker's does; these cases are about the list.
    fireEvent.click(screen.getByRole("button", { name: /^Members / }));
    return { onChange, values };
  }

  it("adds on a plain click instead of replacing — the defect that retired the old control", () => {
    const { values } = mount(["i1", "i2", "i3"]);
    fireEvent.click(screen.getByRole("option", { name: /Marinara/ }));
    expect([...values()]).toEqual(["i1", "i2", "i3", "i4"]);
  });

  it("removes on a second click, so the same gesture undoes itself", () => {
    const { values } = mount(["i1", "i2"]);
    fireEvent.click(screen.getByRole("option", { name: /Bún bò Huế/ }));
    expect([...values()]).toEqual(["i1"]);
  });

  it("marks what is chosen, so the list itself answers 'is this one in'", () => {
    mount(["i2"]);
    const chosen = screen.getByRole("option", { name: /Bún bò Huế/ });
    expect(chosen.getAttribute("aria-selected")).toBe("true");
    expect(
      screen.getByRole("option", { name: /Margherita/ }).getAttribute("aria-selected"),
    ).toBe("false");
  });

  it("keeps the whole selection on screen while a query hides most of the list", () => {
    // The reason the chips exist. With three chosen and a query that matches one, the other two
    // leave the list — and if the chips went with them, "what have I picked" would be a question
    // you answer by clearing the search.
    mount(["i1", "i2", "i3"]);
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "margh" } });
    expect(screen.getAllByRole("option")).toHaveLength(1);
    for (const name of ["Bánh mì thịt nguội", "Bún bò Huế", "Margherita"]) {
      expect(screen.getByRole("button", { name: `${LABELS.removeLabel}: ${name}` })).toBeTruthy();
    }
  });

  it("folds a query typed in capitals, as the single picker does", () => {
    mount([]);
    fireEvent.input(screen.getByRole("combobox"), { target: { value: "MARGH" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Margherita"]);
  });

  it("removes exactly one choice from its chip, and leaves the rest", () => {
    const { values } = mount(["i1", "i2", "i3"]);
    fireEvent.click(
      screen.getByRole("button", { name: `${LABELS.removeLabel}: Bún bò Huế` }),
    );
    expect([...values()]).toEqual(["i1", "i3"]);
  });

  it("toggles the active row on Enter, so the whole control works without a mouse, and scrolls active item into view", () => {
    const { values } = mount([]);
    const search = screen.getByRole("combobox");
    const options = screen.getAllByRole("option");
    const scrollSpy = vi.fn();
    if (options[2]) {
      options[2].scrollIntoView = scrollSpy;
    }

    expect(search.getAttribute("aria-activedescendant")).toBe(options[0]?.id);

    fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(search.getAttribute("aria-activedescendant")).toBe(options[1]?.id);

    fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(scrollSpy).toHaveBeenCalledWith({ block: "nearest" });
    expect(search.getAttribute("aria-activedescendant")).toBe(options[2]?.id);

    fireEvent.keyDown(search, { key: "Enter" });
    expect([...values()]).toEqual(["i3"]);
  });
});

// The same checklist, for the multi picker (ADR-0320), plus the keyboard's way to take a choice off.
describe("the multi-choice picker's accessibility checklist", () => {
  function mount(
    initial: string[] = [],
    extra: { open?: () => boolean; onOpenChange?: (open: boolean) => void } = {},
  ) {
    const [values, setValues] = createSignal<readonly string[]>(initial);
    const onChange = vi.fn((next: string[]) => setValues(next));
    render(() => (
      <MultiComboboxField
        label="Members"
        values={values()}
        options={ITEMS}
        onChange={onChange}
        searchLabel={LABELS.searchLabel}
        emptyLabel={LABELS.emptyLabel}
        removeLabel={LABELS.removeLabel}
        open={extra.open?.()}
        onOpenChange={extra.onOpenChange}
      />
    ));
    return { onChange, values };
  }
  const trigger = () => screen.getByRole("button", { name: /^Members / });
  const search = () => screen.getByRole("combobox", { name: LABELS.searchLabel });

  it("1. names every part and gives each option a finger-sized row", () => {
    mount();
    expect(trigger().getAttribute("aria-haspopup")).toBe("listbox");
    expect(trigger().getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("listbox")).toBeNull();
    fireEvent.click(trigger());
    expect(trigger().getAttribute("aria-expanded")).toBe("true");
    const list = screen.getByRole("listbox", { name: "Members" });
    expect(search().getAttribute("aria-controls")).toBe(list.id);
    expect(list.getAttribute("aria-multiselectable")).toBe("true");
    for (const option of screen.getAllByRole("option")) {
      expect(option.classList.contains("min-h-touch")).toBe(true);
    }
  });

  it("2. opens on ArrowDown and moves with arrows, Home and End, then toggles on Enter and stays open", async () => {
    const { values } = mount();
    fireEvent.keyDown(trigger(), { key: "ArrowDown" });
    const options = screen.getAllByRole("option");
    await waitFor(() => expect(document.activeElement).toBe(search()));
    const activeId = () => search().getAttribute("aria-activedescendant");
    fireEvent.keyDown(search(), { key: "End" });
    expect(activeId()).toBe(options[3]?.id);
    fireEvent.keyDown(search(), { key: "ArrowDown" });
    expect(activeId()).toBe(options[3]?.id);
    fireEvent.keyDown(search(), { key: "Home" });
    expect(activeId()).toBe(options[0]?.id);
    fireEvent.keyDown(search(), { key: "ArrowDown" });
    fireEvent.keyDown(search(), { key: "Enter" });
    fireEvent.keyDown(search(), { key: "End" });
    fireEvent.keyDown(search(), { key: "Enter" });
    expect([...values()]).toEqual(["i2", "i4"]);
    expect(screen.getByRole("listbox")).toBeTruthy();
    expect(document.activeElement).toBe(search());
  });

  it("3. filters on a fragment or a keyword and says politely how many rows match, or none", () => {
    mount();
    fireEvent.click(trigger());
    const status = screen.getByRole("status");
    expect(status.getAttribute("aria-live")).toBe("polite");
    expect(status.textContent).toBe("4 results");
    fireEvent.input(search(), { target: { value: "cà chua" } });
    expect(screen.getAllByRole("option").map((node) => node.textContent)).toEqual(["Marinara"]);
    expect(status.textContent).toBe("1 result");
    fireEvent.input(search(), { target: { value: "phở" } });
    expect(screen.getByRole("status").textContent).toBe(LABELS.emptyLabel);
  });

  it("4. closes on Escape or Tab and leaves focus on the trigger", () => {
    const { onChange } = mount();
    fireEvent.click(trigger());
    fireEvent.keyDown(search(), { key: "Escape" });
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(document.activeElement).toBe(trigger());
    fireEvent.click(trigger());
    fireEvent.keyDown(search(), { key: "Tab" });
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(document.activeElement).toBe(trigger());
    expect(onChange).not.toHaveBeenCalled();
  });

  it("5. keeps focus in the field after a touch choice, and hands it to the trigger after a chip's ×", () => {
    const { values } = mount(["i1"]);
    fireEvent.click(trigger());
    const option = screen.getByRole("option", { name: "Margherita" });
    fireEvent.pointerDown(option, { pointerType: "touch" });
    fireEvent.click(option);
    expect([...values()]).toEqual(["i1", "i3"]);
    expect(document.activeElement).toBe(search());
    fireEvent.click(screen.getByRole("button", { name: `${LABELS.removeLabel}: Bánh mì thịt nguội` }));
    expect([...values()]).toEqual(["i3"]);
    expect(document.activeElement).toBe(trigger());
  });

  it("6. reports every open and close to a caller that controls it, and obeys `open`", () => {
    const [open, setOpen] = createSignal(false);
    const onOpenChange = vi.fn((next: boolean) => setOpen(next));
    mount([], { open, onOpenChange });
    fireEvent.click(trigger());
    expect(onOpenChange).toHaveBeenLastCalledWith(true);
    fireEvent.input(search(), { target: { value: "mari" } });
    fireEvent.keyDown(search(), { key: "Escape" });
    expect(onOpenChange).toHaveBeenLastCalledWith(false);
    setOpen(true);
    expect(screen.getAllByRole("option")).toHaveLength(ITEMS.length);
    setOpen(false);
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(onOpenChange).toHaveBeenCalledTimes(2);
  });

  it("7. takes the last chosen value off with Backspace in an empty search box, and only then", async () => {
    const { values } = mount(["i1", "i3"]);
    fireEvent.click(trigger());
    await waitFor(() => expect(document.activeElement).toBe(search()));
    fireEvent.input(search(), { target: { value: "b" } });
    fireEvent.keyDown(search(), { key: "Backspace" });
    expect([...values()]).toEqual(["i1", "i3"]);
    fireEvent.input(search(), { target: { value: "" } });
    fireEvent.keyDown(search(), { key: "Backspace" });
    expect([...values()]).toEqual(["i1"]);
    expect(screen.queryByRole("button", { name: `${LABELS.removeLabel}: Margherita` })).toBeNull();
    expect(document.activeElement).toBe(search());
  });
});
