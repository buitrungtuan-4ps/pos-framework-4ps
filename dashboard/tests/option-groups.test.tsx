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
  optionLinkBody,
  optionPrice,
  percentFromBps,
  type PricingDraft,
  signedAmount,
  withOverride,
} from "../src/lib/option-groups";
import { GroupOrder } from "../src/screens/catalog/GroupOrder";
import { OptionGroupEditor } from "../src/screens/catalog/OptionGroupEditor";

const priced = (mode: PricingDraft["mode"], amount: number | null, bps: number | null): PricingDraft => ({
  mode,
  amount,
  bps,
});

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

describe("an option's price", () => {
  it("is each mode's price from the item, or its own", () => {
    const item = 40_000;
    expect(optionPrice(priced("OPTION_PRICE_MODE_INHERIT", null, null), item)).toBe(40_000);
    expect(optionPrice(priced("OPTION_PRICE_MODE_FIXED", 25_000, null), item)).toBe(25_000);
    expect(optionPrice(priced("OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT", 10_000, null), item)).toBe(50_000);
    expect(optionPrice(priced("OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT", -5_000, null), item)).toBe(35_000);
    expect(optionPrice(priced("OPTION_PRICE_MODE_ITEM_PLUS_PERCENT", null, 1_250), item)).toBe(45_000);
    expect(optionPrice(priced("OPTION_PRICE_MODE_FREE", null, null), item)).toBe(0);
  });

  it("cannot be offered from an unpriced item, except fixed or free", () => {
    for (const mode of [
      "OPTION_PRICE_MODE_INHERIT",
      "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT",
      "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT",
    ] as const) {
      expect(optionPrice(priced(mode, 1, 1), null)).toBeNull();
    }
    expect(optionPrice(priced("OPTION_PRICE_MODE_FIXED", 9, null), null)).toBe(9);
    expect(optionPrice(priced("OPTION_PRICE_MODE_FREE", null, null), null)).toBe(0);
  });

  it("rounds a percentage half away from zero, once", () => {
    const at = (bps: number, minor: number) =>
      optionPrice(priced("OPTION_PRICE_MODE_ITEM_PLUS_PERCENT", null, bps), minor);
    expect(at(1_050, 1_001)).toBe(1_106);
    expect(at(1_500, 1_010)).toBe(1_162);
    expect(at(-1_500, 1_010)).toBe(858);
  });
});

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

  function mount(initial: GroupDraft) {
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
        previewPrices={new Map([["L", 40_000]])}
        currency="VND"
      />
    ));
    return draft;
  }

  it("shows what an option comes to as its price mode changes", () => {
    const draft = mount({ ...newGroupDraft(), name: "Size", options: [newOption("L"), newOption("M")] });
    const large = document.querySelector('[data-option-row="L"]') as HTMLElement;
    const medium = document.querySelector('[data-option-row="M"]') as HTMLElement;
    expect(large.querySelector('[data-preview="option-price"]')?.textContent).toContain("40,000");
    expect(medium.querySelector('[data-preview="option-price"]')?.textContent).toBe(
      "Not offered: the item has no price on this channel",
    );

    fireEvent.click(large.querySelector('[data-step-value="OPTION_PRICE_MODE_ITEM_PLUS_PERCENT"]') as HTMLElement);
    const percent = screen.getByLabelText(/^Percent added/) as HTMLInputElement;
    fireEvent.input(percent, { target: { value: "15" } });
    expect(draft().options[0]).toMatchObject({ mode: "OPTION_PRICE_MODE_ITEM_PLUS_PERCENT", bps: 1_500 });
    expect(large.querySelector('[data-preview="option-price"]')?.textContent).toContain("46,000");

    fireEvent.click(medium.querySelector('[data-step-value="OPTION_PRICE_MODE_FREE"]') as HTMLElement);
    expect(medium.querySelector('[data-preview="option-price"]')?.textContent).toContain("0");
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
    fireEvent.click(screen.getByRole("button", { name: "Item" }));
    fireEvent.click(screen.getByRole("option", { name: "Margherita" }));
    fireEvent.click(screen.getByRole("button", { name: "Move G3 up" }));
    await waitFor(() => expect(refetch).toHaveBeenCalled());
    expect(updateModifierGroup.mock.calls.map(([id, , fields, etag]) => [id, fields.assignments[0].sort, etag])).toEqual([
      ["G3", 1, '"G3"'],
      ["G2", 2, '"G2"'],
    ]);
  });
});
