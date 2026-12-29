// The currency new money starts in: the store's own, else the one the chain's stores share, else
// nothing, so the form asks. It was đồng for every chain in every country.

import { beforeEach, describe, expect, it, vi } from "vitest";

import { startingCurrency } from "../src/lib/starting-currency";

const effectiveConfig = vi.fn();
const storeCountries = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    effectiveConfig: (tenant: string, store: string) => effectiveConfig(tenant, store),
    listCountries: () =>
      Promise.resolve([
        { code: "VN", currency_code: "VND" },
        { code: "JP", currency_code: "JPY" },
        { code: "IN", currency_code: "INR" },
      ]),
  },
}));
vi.mock("../src/api/country-scope", () => ({ storeCountries: () => storeCountries() }));

const at = (...countries: (string | undefined)[]) =>
  storeCountries.mockResolvedValue(countries.map((country_code, index) => ({ store_id: `s${index}`, country_code })));

beforeEach(() => {
  vi.clearAllMocks();
  effectiveConfig.mockResolvedValue(null);
});

describe("the currency new money starts in", () => {
  it("is what the store in context bills in, even in a chain of several countries", async () => {
    at("VN", "IN");
    effectiveConfig.mockResolvedValue({ locale: { currency_code: "INR", country_code: "IN" } });
    expect(await startingCurrency("t", "s1")).toBe("INR");
  });

  it("is the currency every store shares, and a store with no country yet is no vote against it", async () => {
    at("JP", undefined, "JP");
    expect(await startingCurrency("t", "")).toBe("JPY");
    // A store in context that has published nothing yet follows its chain.
    expect(await startingCurrency("t", "s1")).toBe("JPY");
    effectiveConfig.mockRejectedValue(new Error("unreachable"));
    expect(await startingCurrency("t", "s1")).toBe("JPY");
  });

  it("is not guessed for a chain in two countries, nor for one with no store open yet", async () => {
    at("VN", "JP");
    expect(await startingCurrency("t", "")).toBe("");
    at();
    expect(await startingCurrency("t", "")).toBe("");
  });
});
