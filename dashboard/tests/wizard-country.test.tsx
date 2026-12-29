// HQ's new-store wizard (UX Phase 2) asks for the name, the brand and the country, and shows the
// choice of a preset for that country (a starter where the country's pack states one) or another store to start from (ADR-0262 decision 6). The country rides to the Store profile group in Settings, which chooses
// it on a store that names none.

import { createSignal } from "solid-js";
import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Country } from "../src/api/schemas";
import { setLocale, t } from "../src/i18n";
import { useCountryFromLink } from "../src/lib/country-from-link";
import { NewStore } from "../src/screens/NewStore";
import { selectTenant } from "../src/state/session";

vi.mock("../src/api/client", () => ({
  api: {
    listBrands: () => Promise.resolve([]),
    listStores: () => Promise.resolve([{ store_id: "01SRCSTOREAAAAAAAAAAAAAAAA", name: "Bến Thành (demo)", status: "active" }]),
    listCountries: () =>
      Promise.resolve(
        ["VN", "JP", "ZZ"].map((code) => ({
          code,
          currency_code: code === "JP" ? "JPY" : "VND",
          prices_include_tax: code === "JP",
          receipt_required_sections: [],
          einvoice_symbols: code === "VN",
          starter: {
            tax_classes: [],
            reason_codes: [],
            stations: code === "VN" ? [{ en: "Kitchen", translations: {} }] : [],
            has_dated_rate: false,
          },
        })),
      ),
  },
  ApiError: class ApiError extends Error {},
}));

afterEach(cleanup);

describe("the wizard's first step", () => {
  beforeEach(() => {
    setLocale("en");
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Chain (demo)");
  });

  it("asks for the country, without the reference country, and offers the country's preset or a store to copy", async () => {
    render(() => (
      <MemoryRouter>
        <Route path="/" component={NewStore} />
      </MemoryRouter>
    ));
    const country = screen.getByLabelText(new RegExp(`^${t("wizard.country")}`));
    await waitFor(() => expect(country.textContent).toContain("Vietnam"));
    expect(country.textContent).toContain("Japan");
    expect(country.textContent).not.toContain("ZZ");
    const copy = screen.getByLabelText(new RegExp(`^${t("wizard.copyFrom")}`)) as HTMLSelectElement;
    expect(copy.disabled).toBe(false);
    await waitFor(() => expect(copy.textContent).toContain("Copy the setup of Bến Thành (demo)"));
    // The starter is the country's pack's (ADR-0375): offered once Vietnam is chosen, not before.
    expect(copy.textContent).not.toContain("starter");
    fireEvent.change(country, { target: { value: "VN" } });
    await waitFor(() => expect(copy.textContent).toContain("Vietnam starter"));
    expect(screen.queryByText(t("wizard.issueKey"))).toBeNull();
  });
});

describe("the country carried in a link", () => {
  it("is chosen once, on a store that names none, when the registry knows it", () => {
    window.history.replaceState(null, "", "/t/x/settings?store=s&node=store&country=vn");
    const chosen: string[] = [];
    const [ready, setReady] = createSignal(false);
    const [current] = createSignal("");
    const known = [{ code: "VN" }] as Country[];
    render(() => {
      useCountryFromLink(ready, current, () => known, (code) => chosen.push(code));
      return null;
    });
    expect(chosen).toEqual([]);
    setReady(true);
    expect(chosen).toEqual(["VN"]);
    setReady(false);
    setReady(true);
    expect(chosen).toEqual(["VN"]);
  });

  it("leaves a store that names a country alone", () => {
    window.history.replaceState(null, "", "/t/x/settings?store=s&node=store&country=VN");
    const chosen: string[] = [];
    render(() => {
      useCountryFromLink(() => true, () => "JP", () => [{ code: "VN" }] as Country[], (code) => chosen.push(code));
      return null;
    });
    expect(chosen).toEqual([]);
    window.history.replaceState(null, "", "/");
  });
});
