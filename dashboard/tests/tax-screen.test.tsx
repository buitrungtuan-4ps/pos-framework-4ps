// One Tax screen (UX Phase 2): the tax classes, the rate grid and whether the store's menu prices
// include tax, on one page, against a mocked cloud. The catalogue's Tax classes tab still works and
// points here.

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { TaxRates } from "../src/screens/TaxRates";
import { pricesIncludeTax } from "../src/screens/tax/PriceBasis";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01M2219QK4T3W6Z0Y8FBQ2X5MV";
const effectiveConfig = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listTaxClasses: () =>
      Promise.resolve([
        { tax_class_id: "01TAXCLASSFOODAAAAAAAAAAAA", tenant_id: TENANT, name: "VAT 8% (demo)", status: "active", etag: "1" },
      ]),
    listTaxRates: () => Promise.resolve({ value: [], etag: null }),
    configNodes: () => Promise.resolve({ current_version_id: null, nodes: [] }),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
  },
  ApiError: class ApiError extends Error {},
}));

describe("the published price basis", () => {
  it("reads locale.prices_include_tax, and anything else as not set", () => {
    expect(pricesIncludeTax({ locale: { prices_include_tax: true } })).toBe(true);
    expect(pricesIncludeTax({ locale: { prices_include_tax: false } })).toBe(false);
    expect(pricesIncludeTax({ locale: {} })).toBeNull();
    expect(pricesIncludeTax(null)).toBeNull();
    expect(pricesIncludeTax({ locale: "VN" })).toBeNull();
  });
});

describe("the Tax screen", () => {
  beforeEach(() => {
    setLocale("vi");
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
    selectTenant(TENANT, "Chuỗi (demo)");
    selectStore(STORE, "Bến Thành (demo)");
    effectiveConfig.mockResolvedValue({ locale: { prices_include_tax: true } });
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
    selectStore("", "");
  });

  it("holds the classes, the rates and whether prices include tax", async () => {
    render(() => <TaxRates />);
    expect(screen.getByRole("heading", { name: t("taxRates.title") })).toBeTruthy();
    expect(t("taxRates.title")).toBe("Thuế");
    await waitFor(() => expect(screen.getAllByText("VAT 8% (demo)").length).toBeGreaterThan(0));
    expect(screen.getByText(t("taxRates.grid"))).toBeTruthy();
    await waitFor(() =>
      expect(screen.getByText("Giá thực đơn ở Bến Thành (demo) đã gồm thuế.")).toBeTruthy(),
    );
    const change = screen.getByRole("link", { name: t("taxScreen.priceBasisChange") });
    expect(change.getAttribute("href")).toBe(`/t/${TENANT}/settings?store=${STORE}&node=store`);
  });

  it("says a store that never had the setting applied has none", async () => {
    effectiveConfig.mockResolvedValue(null);
    render(() => <TaxRates />);
    await waitFor(() =>
      expect(screen.getByText("Bến Thành (demo) chưa áp dụng cài đặt này.")).toBeTruthy(),
    );
  });
});
