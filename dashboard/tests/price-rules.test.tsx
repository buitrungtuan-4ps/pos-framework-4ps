// Channel prices (ADR-0292): a channel's prices follow a base channel's, and a delivery app's price
// list under a channel follows a base the same way (ADR-0300). The derivation cases are
// `pos_core::menu::derive_channel_price`'s own, so the preview and the compiler cannot disagree on
// arithmetic without one of these failing.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { MenuPriceRule } from "../src/api/price-rules";
import type { MenuPlacement } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import {
  bodyFromDraft,
  bpsFromTyped,
  draftFromRule,
  newRuleDraft,
  percentText,
  previewRows,
  type RuleDraft,
  ruleGap,
} from "../src/lib/price-rules";
import { setStoreId, setTenantId } from "../src/state/session";
import { PriceRules } from "../src/screens/catalog/PriceRules";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });
const quoteDrafts = vi.fn();
const listMenus = vi.fn();
const listItems = vi.fn();
const listPlacements = vi.fn();
const listPriceRules = vi.fn();
const putPriceRule = vi.fn();
const deletePriceRule = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listMenus: (...args: unknown[]) => listMenus(...args),
    listItems: (...args: unknown[]) => listItems(...args),
    listPlacements: (...args: unknown[]) => listPlacements(...args),
  },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/quote", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/api/quote")>()),
  quoteDrafts: (...args: unknown[]) => quoteDrafts(...args),
}));
vi.mock("../src/api/price-rules", () => ({
  listPriceRules: (...args: unknown[]) => listPriceRules(...args),
  putPriceRule: (...args: unknown[]) => putPriceRule(...args),
  deletePriceRule: (...args: unknown[]) => deletePriceRule(...args),
}));

const DINE_IN = "SALES_CHANNEL_DINE_IN";
const DELIVERY = "SALES_CHANNEL_DELIVERY";
const rule = (mode: RuleDraft["mode"], amount: number | null, bps: number | null, step: number) => ({
  mode,
  amount,
  bps,
  step,
});

function placement(id: string, prices: Record<string, number>): MenuPlacement {
  return {
    menu_item_id: id,
    prices: Object.entries(prices).map(([sales_channel, amount_minor]) => ({
      sales_channel,
      unit_price: { currency_code: "VND", amount_minor },
    })),
  } as MenuPlacement;
}

const stored = (channel: string, base: string): MenuPriceRule =>
  ({
    tenant_id: "T",
    menu_id: "M",
    sales_channel: channel,
    base_sales_channel: base,
    adjust_mode: "PRICE_ADJUST_MODE_PLUS_PERCENT",
    bps: 1_500,
    rounding_step: 1_000,
  }) as MenuPriceRule;

describe("the preview", () => {
  it("lays POS Cloud's prices beside the typed ones: a typed channel price wins, no base sells nothing", () => {
    const draft = { ...newRuleDraft(DELIVERY, DINE_IN), ...rule("PRICE_ADJUST_MODE_PLUS_PERCENT", null, 1_500, 1_000) };
    const placements = [
      placement("A", { [DINE_IN]: 159_000 }),
      placement("B", { [DINE_IN]: 100_000, [DELIVERY]: 99_000 }),
      placement("C", { SALES_CHANNEL_TAKEAWAY: 50_000 }),
      placement("D", { [DINE_IN]: 10_000 }),
    ];
    const view = {
      sales_channel: DELIVERY,
      items: [
        { menu_item_id: "A", base_unit_price: vnd(183_000), line: {}, options: [] },
        { menu_item_id: "B", base_unit_price: vnd(99_000), line: {}, options: [] },
        { menu_item_id: "C", line: {}, options: [] },
        { menu_item_id: "D", line: { refusal_reason: "TAX_RATE_NOT_CONFIGURED" }, options: [] },
      ],
    } as never;
    expect(previewRows(placements, draft, view).map((row) => [row.menuItemId, row.result?.amount_minor ?? null, row.source])).toEqual([
      ["A", 183_000, "derived"],
      ["B", 99_000, "typed"],
      ["C", null, "noBase"],
      ["D", null, "refused"],
    ]);
    expect(previewRows(placements, draft, null).every((row) => row.source === "pending")).toBe(true);
  });
});

describe("a rule's form", () => {
  it("sends only the figure its mode takes", () => {
    const base = newRuleDraft(DELIVERY, DINE_IN);
    expect(bodyFromDraft({ ...base, mode: "PRICE_ADJUST_MODE_PLUS_PERCENT", bps: 1_500, amount: 9, step: 1_000 })).toEqual({
      base_sales_channel: DINE_IN,
      adjust_mode: "PRICE_ADJUST_MODE_PLUS_PERCENT",
      bps: 1_500,
      rounding_step: 1_000,
    });
    expect(bodyFromDraft({ ...base, bps: 7 })).toEqual({
      base_sales_channel: DINE_IN,
      adjust_mode: "PRICE_ADJUST_MODE_NONE",
      rounding_step: 0,
    });
    expect(draftFromRule(stored(DELIVERY, DINE_IN))).toEqual({
      channel: DELIVERY,
      priceList: "",
      base: DINE_IN,
      mode: "PRICE_ADJUST_MODE_PLUS_PERCENT",
      amount: null,
      bps: 1_500,
      step: 1_000,
    });
  });

  it("names what the cloud would refuse", () => {
    const others = [stored(DELIVERY, DINE_IN)];
    expect(ruleGap(newRuleDraft(DINE_IN, DINE_IN), [])).toBe("priceRules.gap.sameChannel");
    expect(ruleGap(newRuleDraft("SALES_CHANNEL_QR", DELIVERY), others)).toBe("priceRules.gap.baseDerived");
    expect(ruleGap(newRuleDraft(DINE_IN, "SALES_CHANNEL_TAKEAWAY"), others)).toBe("priceRules.gap.channelIsBase");
    expect(ruleGap({ ...newRuleDraft("SALES_CHANNEL_QR", DINE_IN), mode: "PRICE_ADJUST_MODE_PLUS_AMOUNT" }, others)).toBe(
      "priceRules.gap.figure",
    );
    expect(ruleGap({ ...newRuleDraft("SALES_CHANNEL_QR", DINE_IN), step: -1 }, others)).toBe("priceRules.gap.step");
    expect(ruleGap(newRuleDraft("SALES_CHANNEL_QR", DINE_IN), others)).toBeNull();
    // Editing the delivery rule itself is not a conflict with its own stored row.
    expect(ruleGap(newRuleDraft(DELIVERY, DINE_IN), others)).toBeNull();
  });

  it("names a price list's rule by its code and holds it to the same typed base (ADR-0300)", () => {
    const listed = { ...stored(DELIVERY, DINE_IN), price_list_code: "APP_A" } as MenuPriceRule;
    expect(draftFromRule(listed).priceList).toBe("APP_A");
    expect(bodyFromDraft(newRuleDraft(DELIVERY, DINE_IN, "APP_A"))).toEqual({
      price_list_code: "APP_A",
      base_sales_channel: DINE_IN,
      adjust_mode: "PRICE_ADJUST_MODE_NONE",
      rounding_step: 0,
    });
    const others = [stored(DELIVERY, DINE_IN), listed];
    expect(ruleGap(newRuleDraft(DELIVERY, DINE_IN, "app a"), others)).toBe("priceRules.gap.priceList");
    expect(ruleGap(newRuleDraft("SALES_CHANNEL_QR", DELIVERY, "APP_B"), others)).toBe("priceRules.gap.baseDerived");
    // A list's rule derives no channel: dine-in may still be its base, and the list sits beside delivery's.
    expect(ruleGap(newRuleDraft(DELIVERY, DINE_IN, "APP_B"), others)).toBeNull();
    expect(ruleGap(newRuleDraft("SALES_CHANNEL_TAKEAWAY", "SALES_CHANNEL_QR"), [listed])).toBeNull();
    // A list's rule may start from its own channel's typed price (ADR-0302), unless a rule derives it.
    expect(ruleGap(newRuleDraft(DELIVERY, DELIVERY, "APP_B"), [listed])).toBeNull();
    expect(ruleGap(newRuleDraft(DELIVERY, DELIVERY, "APP_B"), others)).toBe("priceRules.gap.baseDerived");
    const view = {
      sales_channel: DELIVERY,
      items: [
        { menu_item_id: "A", base_unit_price: vnd(180_000), line: {}, options: [] },
        { menu_item_id: "B", base_unit_price: vnd(99_000), line: {}, options: [] },
      ],
    } as never;
    const rows = previewRows(
      [placement("A", { [DINE_IN]: 150_000 }), placement("B", { [DELIVERY]: 99_000 })],
      newRuleDraft(DELIVERY, DINE_IN, "APP_A"),
      view,
    );
    expect(rows.map((row) => row.source)).toEqual(["derived", "channel"]);
  });

  it("reads a percentage as signed basis points", () => {
    expect(bpsFromTyped("15")).toBe(1_500);
    expect(bpsFromTyped("-2,5")).toBe(-250);
    expect(bpsFromTyped("1000.5")).toBeNull();
    expect(percentText(-250)).toBe("-2.5");
  });
});

describe("the Channel prices tab", () => {
  beforeEach(() => {
    setLocale("en");
    setTenantId("01TENANT000000000000000001");
    setStoreId("01STORE0000000000000000001");
    // POS Cloud prices the draft through pos-core; the test answers as it would for +18 % at 1,000.
    quoteDrafts.mockImplementation((body: { draft_price_rule?: { rule: { bps?: number } } }) =>
      Promise.resolve({
        sales_channel: "SALES_CHANNEL_TAKEAWAY",
        items: [
          {
            menu_item_id: "A",
            base_unit_price: vnd(body.draft_price_rule?.rule.bps === 1_800 ? 188_000 : 159_000),
            line: {},
            options: [],
          },
        ],
      }),
    );
    listMenus.mockResolvedValue([{ menu_id: "M", name: "All day", status: "active" }]);
    listItems.mockResolvedValue([{ menu_item_id: "A", name: "Margherita", name_translations: {} }]);
    listPlacements.mockResolvedValue([placement("A", { [DINE_IN]: 159_000 })]);
    listPriceRules.mockResolvedValue([]);
    putPriceRule.mockResolvedValue({});
  });
  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
  });

  it("previews each item's channel price as the rule is typed, and saves only what the mode takes", async () => {
    render(() => <PriceRules />);
    const add = await screen.findByRole("button", { name: "Add a channel rule" });
    await waitFor(() => expect((add as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(add);

    fireEvent.click(screen.getByRole("radio", { name: "+ %" }));
    fireEvent.input(screen.getByLabelText(/^Percent added/), { target: { value: "18" } });
    // An amount can be typed once the menu's prices have said the currency, and so its decimals.
    await waitFor(() => expect((screen.getByLabelText(/^Round to/) as HTMLInputElement).disabled).toBe(false));
    fireEvent.input(screen.getByLabelText(/^Round to/), { target: { value: "1000" } });
    fireEvent.blur(screen.getByLabelText(/^Round to/));

    const row = (await waitFor(() => { const found = document.querySelector('[data-preview-row="A"]'); if (found === null) throw new Error(document.body.textContent ?? ""); return found; })) as HTMLElement;
    expect(row).toBeDefined();
    const shown = () => document.querySelector('[data-preview-row="A"]')?.textContent ?? "";
    await waitFor(() => expect(shown()).toContain("188,000"));
    expect(shown()).toContain("From the rule");

    // The preview was priced by POS Cloud with the draft rule in the request, after the typing paused.
    expect(quoteDrafts.mock.calls.at(-1)?.[0]).toMatchObject({
      store_id: "01STORE0000000000000000001",
      menu_id: "M",
      menu_item_ids: ["A"],
      draft_price_rule: { sales_channel: "SALES_CHANNEL_TAKEAWAY", rule: { bps: 1_800, rounding_step: 1_000 } },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(putPriceRule).toHaveBeenCalled());
    expect(putPriceRule.mock.calls[0]?.slice(1)).toEqual([
      "M",
      "SALES_CHANNEL_TAKEAWAY",
      { base_sales_channel: DINE_IN, adjust_mode: "PRICE_ADJUST_MODE_PLUS_PERCENT", bps: 1_800, rounding_step: 1_000 },
    ]);
    expect(await screen.findByText(/Saved: Dine-in \+ 18 %, rounded to 1,000/)).toBeDefined();
  });

  it("lists a price list's rule by its code, writes one with its code, and removes it on its own", async () => {
    listPriceRules.mockResolvedValue([
      stored(DELIVERY, DINE_IN),
      { ...stored(DELIVERY, DINE_IN), price_list_code: "APP_A", bps: 2_000 } as MenuPriceRule,
    ]);
    deletePriceRule.mockResolvedValue(undefined);
    render(() => <PriceRules />);
    const listed = await waitFor(() => {
      const found = document.querySelector(`[data-rule="${DELIVERY}/APP_A"]`);
      if (found === null) throw new Error(document.body.textContent ?? "");
      return found as HTMLElement;
    });
    expect(listed.textContent).toContain("Delivery for APP_A");
    expect(listed.textContent).toContain("Dine-in + 20 %");

    fireEvent.click(screen.getByRole("button", { name: "Add a channel rule" }));
    fireEvent.input(screen.getByLabelText(/^Price list/), { target: { value: "app_b" } });
    fireEvent.change(screen.getByLabelText(/^Channel/), { target: { value: DELIVERY } });
    await waitFor(() =>
      expect(quoteDrafts.mock.calls.at(-1)?.[0]).toMatchObject({
        price_list_code: "APP_B",
        draft_price_rule: { rule: { price_list_code: "APP_B" } },
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(putPriceRule).toHaveBeenCalled());
    expect(putPriceRule.mock.calls[0]?.slice(1, 3)).toEqual(["M", DELIVERY]);
    expect(putPriceRule.mock.calls[0]?.[3]).toMatchObject({ price_list_code: "APP_B" });

    await waitFor(() => expect(listPriceRules).toHaveBeenCalledTimes(2));
    const fresh = await waitFor(() => {
      const found = document.querySelector(`[data-rule="${DELIVERY}/APP_A"]`);
      if (found === null) throw new Error("the list is read again");
      return found as HTMLElement;
    });
    const removeButtons = fresh.querySelectorAll("button");
    const remove = removeButtons[removeButtons.length - 1] as HTMLButtonElement;
    await waitFor(() => expect(remove.disabled).toBe(false));
    fireEvent.click(remove);
    await waitFor(() => expect(document.body.textContent).toContain("Remove the rule for Delivery for APP_A?"));
    const confirms = screen.getAllByRole("button", { name: "Remove rule" });
    fireEvent.click(confirms[confirms.length - 1] as HTMLElement);
    await waitFor(() => expect(deletePriceRule).toHaveBeenCalled());
    expect(deletePriceRule.mock.calls[0]?.slice(1)).toEqual(["M", DELIVERY, "APP_A"]);
  });
});
