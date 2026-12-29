// The item form's price (UX Phase 2): one default price typed in the currency's own unit, a price of
// its own for each channel that differs, written to the menu's placement through the routes the menu
// screen uses. The tax class is shown with the percent it charges.

import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { CatalogItem, ChannelPrice, MenuPlacement, TaxRate } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import { joinPrices, samePrices, splitPrices, taxPercent } from "../src/lib/item-price";
import { SALES_CHANNELS } from "../src/lib/channels";
import { createPriceDraft, ItemPriceFields } from "../src/screens/catalog/ItemPrice";
import { setTenantId } from "../src/state/session";

const listMenus = vi.fn();
const listPlacements = vi.fn();
const createPlacement = vi.fn();
const updatePlacement = vi.fn();
const storeCountries = vi.fn();

vi.mock("../src/api/country-scope", () => ({ storeCountries: () => storeCountries() }));

vi.mock("../src/api/client", () => ({
  api: {
    listMenus: (tenant: string) => listMenus(tenant),
    listPlacements: (tenant: string, menu: string) => listPlacements(tenant, menu),
    createPlacement: (...args: unknown[]) => createPlacement(...args),
    updatePlacement: (...args: unknown[]) => updatePlacement(...args),
    listCountries: () => Promise.resolve([{ code: "VN", currency_code: "VND" }, { code: "JP", currency_code: "JPY" }]),
  },
  ApiError: class ApiError extends Error {},
}));

const vnd = (channel: string, amount: number): ChannelPrice => ({
  sales_channel: channel,
  unit_price: { currency_code: "VND", amount_minor: amount },
});

const ITEM = {
  menu_item_id: "01M2219ITEM000000000000000",
  name: "Margherita (demo)",
  tax_class_id: "01M2219TAX0000000000000000",
} as CatalogItem;

describe("a placement's prices, as a default and the channels that differ", () => {
  it("reads one price everywhere as a default with no overrides", () => {
    const form = splitPrices(
      SALES_CHANNELS.map((channel) => vnd(channel, 189_000)),
      SALES_CHANNELS,
    );
    expect(form).toEqual({ default: 189_000, overrides: {} });
  });

  it("keeps the channel that differs, and one not sold on, as overrides", () => {
    const prices = [
      vnd("SALES_CHANNEL_DINE_IN", 189_000),
      vnd("SALES_CHANNEL_TAKEAWAY", 189_000),
      vnd("SALES_CHANNEL_DELIVERY", 219_000),
      vnd("SALES_CHANNEL_QR", 189_000),
    ];
    const form = splitPrices(prices, SALES_CHANNELS);
    expect(form.default).toBe(189_000);
    expect(form.overrides).toEqual({ SALES_CHANNEL_DELIVERY: 219_000, SALES_CHANNEL_API: null });
    // And back again, to the same four prices: nothing is added, nothing dropped.
    expect(samePrices(joinPrices(form, "VND", SALES_CHANNELS), prices)).toBe(true);
  });

  it("keeps a channel this console does not know", () => {
    const prices = [vnd("SALES_CHANNEL_DINE_IN", 100), vnd("SALES_CHANNEL_KIOSK_NEW", 120)];
    const joined = joinPrices(splitPrices(prices, SALES_CHANNELS), "VND", SALES_CHANNELS);
    expect(joined.find((price) => price.sales_channel === "SALES_CHANNEL_KIOSK_NEW")?.unit_price.amount_minor).toBe(120);
  });
});

describe("a tax class's percent", () => {
  const rate = (channel: string, bps: number): TaxRate =>
    ({ tax_class_id: "vat", sales_channel: channel, rate_bps: bps, components: [] }) as TaxRate;

  it("is one figure when every channel charges the same, and a range when not", () => {
    expect(taxPercent("vat", [rate("SALES_CHANNEL_DINE_IN", 800), rate("SALES_CHANNEL_QR", 800)])).toBe("8%");
    expect(taxPercent("vat", [rate("SALES_CHANNEL_DINE_IN", 800), rate("SALES_CHANNEL_QR", 1000)])).toBe("8–10%");
    expect(taxPercent("vat", [rate("SALES_CHANNEL_DINE_IN", 850)])).toBe("8.5%");
    expect(taxPercent("other", [rate("SALES_CHANNEL_DINE_IN", 800)])).toBeNull();
  });
});

describe("the item form's price", () => {
  beforeEach(() => {
    setLocale("vi");
    setTenantId("tenant-1");
    storeCountries.mockResolvedValue([{ store_id: "s1", country_code: "VN" }]);
    listMenus.mockResolvedValue([
      { menu_id: "menu-1", name: "Thực đơn chính (demo)", status: "active", parent_menu_id: null },
    ]);
    createPlacement.mockResolvedValue(undefined);
    updatePlacement.mockResolvedValue(undefined);
  });
  afterEach(() => {
    cleanup();
    setTenantId("");
    vi.clearAllMocks();
  });

  function mount() {
    const [item] = createSignal<CatalogItem | null>(ITEM);
    const draft = createPriceDraft(item, () => "tenant-1");
    render(() => <ItemPriceFields draft={draft} />);
    return draft;
  }

  it("prices every channel from one default typed in đồng", async () => {
    listPlacements.mockResolvedValue([]);
    const draft = mount();
    const field = await waitFor(() => screen.getByLabelText(/^Giá mặc định/));
    fireEvent.input(field, { target: { value: "189.000" } });
    fireEvent.blur(field);
    await draft.save();
    expect(createPlacement).toHaveBeenCalledTimes(1);
    const [, menu, item, prices, available] = createPlacement.mock.calls[0] as [string, string, string, ChannelPrice[], boolean];
    expect([menu, item, available]).toEqual(["menu-1", ITEM.menu_item_id, true]);
    expect(prices.map((price) => price.unit_price.amount_minor)).toEqual(SALES_CHANNELS.map(() => 189_000));
    expect(updatePlacement).not.toHaveBeenCalled();
  });

  it("writes nothing when the price is unchanged, and the placement when it is", async () => {
    const placement = {
      menu_id: "menu-1",
      menu_item_id: ITEM.menu_item_id,
      menu_section_id: null,
      available: true,
      prices: SALES_CHANNELS.map((channel) => vnd(channel, 189_000)),
      etag: "\"v3\"",
    } as unknown as MenuPlacement;
    listPlacements.mockResolvedValue([placement]);
    const draft = mount();
    await waitFor(() => expect(draft.form().default).toBe(189_000));
    await draft.save();
    expect(updatePlacement).not.toHaveBeenCalled();
    draft.setChannel("SALES_CHANNEL_DELIVERY", 219_000);
    await draft.save();
    expect(updatePlacement).toHaveBeenCalledTimes(1);
    const prices = updatePlacement.mock.calls[0]?.[4] as ChannelPrice[];
    expect(prices.find((price) => price.sales_channel === "SALES_CHANNEL_DELIVERY")?.unit_price.amount_minor).toBe(219_000);
    expect(updatePlacement.mock.calls[0]?.[3]).toBe("\"v3\"");
  });

  it("starts a first price in the currency the chain's stores share", async () => {
    storeCountries.mockResolvedValue([{ store_id: "s1", country_code: "JP" }, { store_id: "s2", country_code: "JP" }]);
    listPlacements.mockResolvedValue([]);
    const draft = mount();
    const field = await waitFor(() => screen.getByLabelText(/^Giá mặc định/));
    fireEvent.input(field, { target: { value: "1500" } });
    fireEvent.blur(field);
    await draft.save();
    const prices = createPlacement.mock.calls[0]?.[3] as ChannelPrice[];
    expect(new Set(prices.map((price) => price.unit_price.currency_code))).toEqual(new Set(["JPY"]));
    expect(screen.queryByLabelText("Tiền tệ")).toBeNull();
  });

  it("asks which currency when the chain sells in two, and shows no amount to type before that", async () => {
    storeCountries.mockResolvedValue([{ store_id: "s1", country_code: "JP" }, { store_id: "s2", country_code: "VN" }]);
    listPlacements.mockResolvedValue([]);
    const draft = mount();
    const currency = await waitFor(() => screen.getByLabelText("Tiền tệ"));
    expect(screen.queryByLabelText(/^Giá mặc định/)).toBeNull();
    fireEvent.change(currency, { target: { value: "JPY" } });
    await waitFor(() => screen.getByLabelText(/^Giá mặc định/));
    expect(draft.currency()).toBe("JPY");
  });
});
