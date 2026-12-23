// Channel prices (ADR-0292): a channel's prices follow a base channel's. The derivation cases are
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
  deriveChannelPrice,
  draftFromRule,
  newRuleDraft,
  percentText,
  previewRows,
  type RuleDraft,
  ruleGap,
} from "../src/lib/price-rules";
import { setTenantId } from "../src/state/session";
import { PriceRules } from "../src/screens/catalog/PriceRules";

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

describe("a derived price", () => {
  it("is pos-core's: the adjustment, then half up to the step", () => {
    expect(deriveChannelPrice(159_000, rule("PRICE_ADJUST_MODE_PLUS_PERCENT", null, 1_800, 1_000))).toBe(188_000);
    expect(deriveChannelPrice(159_000, rule("PRICE_ADJUST_MODE_NONE", null, null, 0))).toBe(159_000);
    expect(deriveChannelPrice(159_500, rule("PRICE_ADJUST_MODE_PLUS_AMOUNT", 5_000, null, 1_000))).toBe(165_000);
    expect(deriveChannelPrice(1_000, rule("PRICE_ADJUST_MODE_PLUS_AMOUNT", -2_000, null, 0))).toBeNull();
  });

  it("moves by at most half a step, onto a multiple of it", () => {
    for (const [base, bps, step] of [
      [123_456, 1_234, 500],
      [99_999, -333, 1_000],
      [7, 4_999, 3],
    ] as const) {
      const unstepped = deriveChannelPrice(base, rule("PRICE_ADJUST_MODE_PLUS_PERCENT", null, bps, 0)) ?? 0;
      const stepped = deriveChannelPrice(base, rule("PRICE_ADJUST_MODE_PLUS_PERCENT", null, bps, step)) ?? 0;
      expect(stepped % step).toBe(0);
      expect(Math.abs(stepped - unstepped) * 2).toBeLessThanOrEqual(step);
    }
  });
});

describe("the preview", () => {
  it("derives from the base, lets a typed channel price win, and sells nothing without a base", () => {
    const draft = { ...newRuleDraft(DELIVERY, DINE_IN), ...rule("PRICE_ADJUST_MODE_PLUS_PERCENT", null, 1_500, 1_000) };
    const rows = previewRows(
      [
        placement("A", { [DINE_IN]: 159_000 }),
        placement("B", { [DINE_IN]: 100_000, [DELIVERY]: 99_000 }),
        placement("C", { SALES_CHANNEL_TAKEAWAY: 50_000 }),
      ],
      draft,
    );
    expect(rows.map((row) => [row.menuItemId, row.result, row.source])).toEqual([
      ["A", 183_000, "derived"],
      ["B", 99_000, "typed"],
      ["C", null, "noBase"],
    ]);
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
    fireEvent.input(screen.getByLabelText(/^Round to/), { target: { value: "1000" } });
    fireEvent.blur(screen.getByLabelText(/^Round to/));

    const row = (await waitFor(() => { const found = document.querySelector('[data-preview-row="A"]'); if (found === null) throw new Error(document.body.textContent ?? ""); return found; })) as HTMLElement;
    expect(row.textContent).toContain("188,000");
    expect(row.textContent).toContain("From the rule");

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(putPriceRule).toHaveBeenCalled());
    expect(putPriceRule.mock.calls[0]?.slice(1)).toEqual([
      "M",
      "SALES_CHANNEL_TAKEAWAY",
      { base_sales_channel: DINE_IN, adjust_mode: "PRICE_ADJUST_MODE_PLUS_PERCENT", bps: 1_800, rounding_step: 1_000 },
    ]);
    expect(await screen.findByText(/Saved: Dine-in \+ 18 %, rounded to 1,000/)).toBeDefined();
  });
});
