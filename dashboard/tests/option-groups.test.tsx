// The option-group editor (ADR-0291): the draft a group is edited in, the body it saves as, and the
// price each option comes to. The price cases are `pos_core::menu::option_price`'s own, so the
// preview and the till cannot disagree on arithmetic without one of these failing.

import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const updateModifierGroup = vi.fn();

vi.mock("../src/api/client", () => ({
  api: { updateModifierGroup: (...args: unknown[]) => updateModifierGroup(...args) },
  ApiError: class ApiError extends Error {},
}));

import type { ModifierGroup } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import {
  bpsFromPercent,
  draftFromGroup,
  draftGap,
  fieldsFromDraft,
  type GroupDraft,
  groupsOnItem,
  moveRow,
  newGroupDraft,
  newOption,
  percentFromBps,
  setsNegativePrice,
  signedAmount,
  withOverride,
} from "../src/lib/option-groups";
import { GroupOrder } from "../src/screens/catalog/GroupOrder";
import { OptionGroupEditor } from "../src/screens/catalog/OptionGroupEditor";
import { optionLinkBody } from "../src/api/option-group-body";


function group(fields: Partial<ModifierGroup>): ModifierGroup {
  return {
    modifier_group_id: "01GROUP0000000000000000001",
    tenant_id: "01TENANT000000000000000001",
    name: "Size",
    min_select: 1,
    max_select: 1,
    member_item_ids: [],
    attached_item_ids: [],
    status: "active",
    pricing_mode: "GROUP_PRICING_MODE_UNSPECIFIED",
    split: false,
    kitchen_only: false,
    name_translations: {},
    options: [],
    assignments: [],
    etag: "\"1\"",
    ...fields,
  } as ModifierGroup;
}

describe("a typed figure", () => {
  it("reads a percentage as signed basis points, digit by digit", () => {
    expect(bpsFromPercent("15")).toBe(1_500);
    expect(bpsFromPercent("2,5")).toBe(250);
    expect(bpsFromPercent("-10")).toBe(-1_000);
    expect(bpsFromPercent("1000")).toBe(100_000);
    expect(bpsFromPercent("1000.01")).toBeNull();
    expect(bpsFromPercent("abc")).toBeNull();
    expect(percentFromBps(-250)).toBe("-2.5");
    expect(percentFromBps(1_500)).toBe("15");
  });

  it("reads a leading minus as money taken off", () => {
    const parse = (text: string) => (/^\d+$/.test(text) ? Number(text) : null);
    expect(signedAmount("-5000", parse)).toBe(-5_000);
    expect(signedAmount("+5000", parse)).toBe(5_000);
    expect(signedAmount("-", parse)).toBeNull();
  });
});

describe("a group's draft", () => {
  it("reads a group authored before options as inheriting options and plain assignments", () => {
    const draft = draftFromGroup(group({ member_item_ids: ["B", "A"], attached_item_ids: ["P"] }));
    expect(draft.options.map((option) => [option.menuItemId, option.mode])).toEqual([
      ["B", "OPTION_PRICE_MODE_INHERIT"],
      ["A", "OPTION_PRICE_MODE_INHERIT"],
    ]);
    expect(draft.assignments).toEqual([
      { menuItemId: "P", minSelect: null, maxSelect: null, sort: 0, overrides: [] },
    ]);
    expect(draft.pricingMode).toBe("GROUP_PRICING_MODE_SUM");
  });

  it("orders stored options by sort, then id, and keeps each one's pricing", () => {
    const draft = draftFromGroup(
      group({
        options: [
          { menu_item_id: "L", price_mode: "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT", price_amount: 50_000, sort: 1 },
          { menu_item_id: "M", price_mode: "OPTION_PRICE_MODE_UNSPECIFIED", sort: 0, preselected: true },
        ],
      }),
    );
    expect(draft.options.map((option) => option.menuItemId)).toEqual(["M", "L"]);
    expect(draft.options[0]).toMatchObject({ mode: "OPTION_PRICE_MODE_INHERIT", preselected: true });
    expect(draft.options[1]).toMatchObject({ amount: 50_000, maxQuantity: 1 });
  });

  it("saves rows in the dragged order and sends only the figure each mode takes", () => {
    const base = newGroupDraft();
    const draft: GroupDraft = {
      ...base,
      name: " Size ",
      options: [
        { ...newOption("M"), amount: 7, bps: 9 },
        { ...newOption("L"), mode: "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT", bps: 1_500, amount: 3 },
      ],
      assignments: [
        withOverride(
          { menuItemId: "P", minSelect: 1, maxSelect: null, sort: 2, overrides: [] },
          "L",
          { mode: "OPTION_PRICE_MODE_FIXED", amount: 60_000 },
        ),
      ],
    };
    const moved = { ...draft, options: moveRow(draft.options, 1, 0) };
    const fields = fieldsFromDraft(moved);
    expect(fields.name).toBe("Size");
    expect(fields.memberItemIds).toEqual(["L", "M"]);
    expect(fields.options).toEqual([
      { menu_item_id: "L", price_mode: "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT", price_bps: 1_500, preselected: false, max_quantity: 1, sort: 0 },
      { menu_item_id: "M", price_mode: "OPTION_PRICE_MODE_INHERIT", preselected: false, max_quantity: 1, sort: 1 },
    ]);
    expect(fields.assignments).toEqual([
      {
        menu_item_id: "P",
        min_select: 1,
        sort: 2,
        option_overrides: [{ menu_item_id: "L", price_mode: "OPTION_PRICE_MODE_FIXED", price_amount: 60_000 }],
      },
    ]);
  });

  it("drops an override that changes nothing or names an option no longer offered", () => {
    const draft: GroupDraft = {
      ...newGroupDraft(),
      name: "Size",
      options: [newOption("M")],
      assignments: [
        {
          menuItemId: "P",
          minSelect: null,
          maxSelect: null,
          sort: 0,
          overrides: [
            { menuItemId: "M", mode: null, amount: null, bps: null, preselected: null },
            { menuItemId: "GONE", mode: "OPTION_PRICE_MODE_FREE", amount: null, bps: null, preselected: null },
          ],
        },
      ],
    };
    expect(fieldsFromDraft(draft).assignments[0]?.option_overrides).toEqual([]);
  });

  it("names the first thing the cloud would refuse", () => {
    const ok: GroupDraft = { ...newGroupDraft(), name: "Size", options: [newOption("M")] };
    expect(draftGap(ok)).toBeNull();
    expect(draftGap({ ...ok, name: " " })).toEqual({ key: "catalog.nameRequired" });
    expect(draftGap({ ...ok, minSelect: 2, maxSelect: 1 })).toEqual({ key: "catalog.groupRuleInvalid" });
    expect(draftGap({ ...ok, options: [{ ...newOption("M"), maxQuantity: 100 }] })).toEqual({
      key: "optionGroups.gap.quantity",
      index: 0,
    });
    expect(
      draftGap({ ...ok, options: [{ ...newOption("M"), mode: "OPTION_PRICE_MODE_FIXED", amount: -1 }] }),
    ).toEqual({ key: "optionGroups.gap.figure", index: 0 });
    expect(
      draftGap({
        ...ok,
        assignments: [{ menuItemId: "P", minSelect: 3, maxSelect: null, sort: 0, overrides: [] }],
      }),
    ).toEqual({ key: "optionGroups.gap.itemRule", index: 0 });
  });

  it("leaves out every link field it is not given, so an archive keeps prices", () => {
    expect(optionLinkBody({})).toEqual({});
    expect(optionLinkBody({ split: false, options: [] })).toEqual({ split: false, options: [] });
  });
});

describe("the groups on one item", () => {
  it("come in the item's own order, then by group id, without archived groups", () => {
    const on = (id: string, sort: number, status: "active" | "archived" = "active") =>
      group({
        modifier_group_id: id,
        name: id,
        status,
        assignments: [{ menu_item_id: "P", sort }],
      });
    const ordered = groupsOnItem([on("G3", 0), on("G1", 1), on("G2", 0), on("G4", 0, "archived")], "P");
    expect(ordered.map((row) => row.modifier_group_id)).toEqual(["G2", "G3", "G1"]);
  });
});

describe("the option-group editor", () => {
  beforeEach(() => setLocale("en"));
  afterEach(cleanup);

  const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });
  // What POS Cloud answered for the draft on the pizza (P): Large +40,000 → 189,000; Medium is not
  // offered there; Extra is refused.
  const PREVIEW = {
    sales_channel: "SALES_CHANNEL_DINE_IN",
    items: [
      {
        menu_item_id: "P",
        base_unit_price: vnd(149_000),
        line: { unit_price: vnd(149_000) },
        options: [
          { menu_item_id: "L", price: vnd(40_000), line: { unit_price: vnd(189_000) } },
          { menu_item_id: "M", line: { refusal_reason: "NOT_OFFERED" } },
        ],
      },
    ],
  } as never;

  function mount(
    initial: GroupDraft,
    preview: unknown = null,
    moneyOff: { may: boolean; stored: GroupDraft | null } = { may: true, stored: null },
  ) {
    const [draft, setDraft] = createSignal(initial);
    render(() => (
      <OptionGroupEditor
        draft={draft()}
        onChange={setDraft}
        items={[
          { menuItemId: "M", name: "Medium", keywords: [] },
          { menuItemId: "L", name: "Large", keywords: [] },
          { menuItemId: "P", name: "Margherita", keywords: [] },
        ]}
        preview={preview as never}
        currency="VND"
        moneyOff={moneyOff}
      />
    ));
    return draft;
  }

  it("shows what each option comes to on the first item, as POS Cloud priced it", () => {
    const draft = mount(
      {
        ...newGroupDraft(),
        name: "Size",
        options: [newOption("L"), newOption("M")],
        assignments: [{ menuItemId: "P", minSelect: null, maxSelect: null, sort: 0, overrides: [] }],
      },
      PREVIEW,
    );
    const large = document.querySelector('[data-option-row="L"]') as HTMLElement;
    const medium = document.querySelector('[data-option-row="M"]') as HTMLElement;
    expect(large.querySelector('[data-preview="option-price"]')?.textContent).toMatch(/\+ 40,000.* · 189,000.* on Margherita/);
    expect(medium.querySelector('[data-preview="option-price"]')?.textContent).toBe(
      "This item does not offer that option on this channel.",
    );
    // A mode change edits the draft; the price shown is POS Cloud's answer to it, not the console's.
    fireEvent.click(large.querySelector('[data-step-value="OPTION_PRICE_MODE_ITEM_PLUS_PERCENT"]') as HTMLElement);
    fireEvent.input(screen.getByLabelText(/^Percent added/), { target: { value: "15" } });
    expect(draft().options[0]).toMatchObject({ mode: "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT", bps: 1_500 });
  });

  it("redraws an option's figures when a new quote arrives", () => {
    const [preview, setPreview] = createSignal<unknown>(PREVIEW);
    const draft = {
      ...newGroupDraft(),
      name: "Size",
      options: [newOption("L")],
      assignments: [{ menuItemId: "P", minSelect: null, maxSelect: null, sort: 0, overrides: [] }],
    };
    render(() => (
      <OptionGroupEditor
        draft={draft}
        onChange={() => {}}
        items={[
          { menuItemId: "L", name: "Large", keywords: [] },
          { menuItemId: "P", name: "Margherita", keywords: [] },
        ]}
        preview={preview() as never}
        currency="VND"
        moneyOff={{ may: true, stored: null }}
      />
    ));
    const shown = () => document.querySelector('[data-option-row="L"] [data-preview="option-price"]')?.textContent;
    expect(shown()).toMatch(/189,000/);
    setPreview({
      sales_channel: "SALES_CHANNEL_DINE_IN",
      items: [
        {
          menu_item_id: "P",
          line: { unit_price: vnd(149_000) },
          options: [{ menu_item_id: "L", price: vnd(0), line: { unit_price: vnd(149_000) } }],
        },
      ],
    });
    expect(shown()).toMatch(/\+ 0.* · 149,000/);
  });

  it("shows nothing for an option before POS Cloud has priced the draft", () => {
    mount({ ...newGroupDraft(), name: "Size", options: [newOption("L")] });
    expect(document.querySelector('[data-option-row="L"] [data-preview="option-price"]')?.textContent).toBe("");
  });

  it("keeps a lone minus while an amount is typed, then takes it off", () => {
    const draft = mount({
      ...newGroupDraft(),
      name: "Size",
      options: [{ ...newOption("L"), mode: "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT", amount: 0 }],
    });
    const amount = screen.getByLabelText(/^Amount added/) as HTMLInputElement;
    fireEvent.input(amount, { target: { value: "-" } });
    expect(amount.value).toBe("-");
    fireEvent.input(amount, { target: { value: "-5000" } });
    expect(draft().options[0]?.amount).toBe(-5_000);
  });

  it("states an item's own rule, and the group's when it sets none", () => {
    mount({
      ...newGroupDraft(),
      name: "Size",
      minSelect: 0,
      maxSelect: 2,
      assignments: [
        { menuItemId: "P", minSelect: 1, maxSelect: null, sort: 0, overrides: [] },
        { menuItemId: "M", minSelect: null, maxSelect: null, sort: 0, overrides: [] },
      ],
    });
    expect(document.querySelector('[data-assignment-row="P"]')?.textContent).toContain("Required: pick 1 to 2");
    expect(document.querySelector('[data-assignment-row="M"]')?.textContent).toContain("Optional: pick up to 2");
  });
  describe("a price that takes money off (ADR-0301)", () => {
    // "No cheese" (N) at the item's price minus 10,000, on the pizza (P).
    const noCheese = (amount: number): GroupDraft => ({
      ...newGroupDraft(),
      name: "Cheese",
      options: [{ ...newOption("N"), mode: "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT", amount }],
      assignments: [{ menuItemId: "P", minSelect: null, maxSelect: null, sort: 0, overrides: [] }],
    });

    it("is set when added or changed, and not when kept, removed or raised", () => {
      expect(setsNegativePrice(noCheese(-10_000), null)).toBe(true);
      expect(setsNegativePrice(noCheese(-5_000), noCheese(-10_000))).toBe(true);
      expect(setsNegativePrice({ ...noCheese(-10_000), name: "Cheese choices" }, noCheese(-10_000))).toBe(false);
      expect(setsNegativePrice(noCheese(5_000), noCheese(-10_000))).toBe(false);
      expect(setsNegativePrice({ ...noCheese(-10_000), options: [] }, noCheese(-10_000))).toBe(false);
      const onPizza = withOverride(noCheese(0).assignments[0]!, "N", {
        mode: "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT",
        bps: -1_000,
      });
      expect(setsNegativePrice({ ...noCheese(0), assignments: [onPizza] }, noCheese(0))).toBe(true);
    });

    it("is read-only when stored, for an admin who may not set one", () => {
      mount(noCheese(-10_000), null, { may: false, stored: noCheese(-10_000) });
      const row = document.querySelector('[data-option-row="N"]') as HTMLElement;
      expect(row.querySelector('[data-locked="negative-price"]')?.textContent).toMatch(
        /-10,000 VND.*Only someone with “Set an option price that takes money off” can change it/,
      );
      expect(screen.queryByLabelText(/^Amount added/)).toBeNull();
      expect((row.querySelector('[data-step-value="OPTION_PRICE_MODE_FREE"]') as HTMLButtonElement).disabled).toBe(true);
    });

    it("says why when typed anew, and an admin who may sees neither", () => {
      mount(noCheese(-10_000), null, { may: false, stored: null });
      expect(document.querySelector('[data-refused="negative-price"]')?.textContent).toBe(
        "A price that takes money off needs its own permission. You need: Set an option price that takes money off. Ask someone who holds it.",
      );
      cleanup();
      mount(noCheese(-10_000), null, { may: true, stored: noCheese(-10_000) });
      expect(document.querySelector("[data-locked], [data-refused]")).toBeNull();
    });
  });
});

describe("the order of groups on an item", () => {
  beforeEach(() => setLocale("en"));
  afterEach(cleanup);

  it("writes only the groups whose place changed, each with its new sort and its own etag", async () => {
    updateModifierGroup.mockResolvedValue({});
    const on = (id: string, sort: number) =>
      group({ modifier_group_id: id, name: id, etag: `"${id}"`, assignments: [{ menu_item_id: "P", sort }] } as Partial<ModifierGroup>);
    const refetch = vi.fn(() => Promise.resolve());
    render(() => (
      <GroupOrder
        groups={[on("G1", 0), on("G2", 1), on("G3", 2)]}
        items={[{ menuItemId: "P", name: "Margherita", keywords: [] }]}
        busy={false}
        setBusy={() => {}}
        refetch={refetch}
      />
    ));
    fireEvent.click(screen.getByRole("button", { name: /^Item / }));
    fireEvent.click(screen.getByRole("option", { name: "Margherita" }));
    fireEvent.click(screen.getByRole("button", { name: "Move G3 up" }));
    await waitFor(() => expect(refetch).toHaveBeenCalled());
    expect(updateModifierGroup.mock.calls.map(([id, , fields, etag]) => [id, fields.assignments[0].sort, etag])).toEqual([
      ["G3", 1, '"G3"'],
      ["G2", 2, '"G2"'],
    ]);
  });

});
