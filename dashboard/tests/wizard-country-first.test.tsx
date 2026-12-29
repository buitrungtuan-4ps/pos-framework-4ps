// The wizard asks the country first and shows that country's own content (UX Phase 4, ADR-0269).
//
// ux-global #2 and #7: a partner opening Japan was offered Vietnam's VAT preset and told about
// Vietnam's e-invoice symbol. The facts now come from the country's pack on `GET /admin/countries`,
// and the starter is its pack's too (ADR-0375), so each country sees its own content or nothing.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it } from "vitest";

import type { Country } from "../src/api/schemas";
import { t } from "../src/i18n";
import { usesSymbols } from "../src/screens/EInvoices";
import { countryFacts } from "../src/screens/new-store/CountryFacts";
import { STARTER, StepOne } from "../src/screens/new-store/StepOne";
import { openPlaces } from "./pick-place";

const BASE = {
  display_name: "",
  decimal_separator: ",",
  group_separator: ".",
  digits_per_group: 3,
  default_retention_days: 365,
  cash_rounding_increment: null,
  cash_denominations: [],
  cash_count_denominations: [],
  setting_defaults: [],
  starter: { tax_classes: [], reason_codes: [], stations: [], has_dated_rate: false },
  currency_exponent: 0,
};

const VIETNAM = {
  ...BASE,
  code: "VN",
  currency_code: "VND",
  default_language: "vi",
  prices_include_tax: false,
  receipt_required_sections: ["RECEIPT_SECTION_MODIFIERS"],
  tax_registration_label: "MST",
  timezone: "Asia/Ho_Chi_Minh",
  einvoice_symbols: true,
  starter: { tax_classes: [], reason_codes: [], stations: [{ en: "Kitchen", translations: {} }], has_dated_rate: true },
} as Country;

const JAPAN = {
  ...BASE,
  code: "JP",
  currency_code: "JPY",
  default_language: "ja",
  prices_include_tax: true,
  receipt_required_sections: [],
  tax_registration_label: "登録番号",
  timezone: "Asia/Tokyo",
  einvoice_symbols: false,
} as Country;

/** A pack that states nothing beyond the required facts, like the reference country. */
const BARE = { ...JAPAN, code: "ZZ", tax_registration_label: undefined, timezone: undefined } as Country;

afterEach(cleanup);

describe("a country's pack, in words", () => {
  it("names Vietnam's caption, timezone, receipt section and e-invoice symbol", () => {
    const facts = countryFacts(VIETNAM);
    expect(facts).toContain("Currency: VND");
    expect(facts).toContain("Prices are quoted before tax");
    expect(facts).toContain('The tax registration prints as "MST"');
    expect(facts).toContain("Timezone: Asia/Ho_Chi_Minh");
    expect(facts.some((fact) => fact.startsWith("E-invoices:"))).toBe(true);
  });

  it("gives Japan its own caption and no e-invoice symbol", () => {
    const facts = countryFacts(JAPAN);
    expect(facts).toContain('The tax registration prints as "登録番号"');
    expect(facts).toContain("Prices are quoted with tax");
    expect(facts.join(" ")).not.toContain("MST");
    expect(facts.some((fact) => fact.startsWith("E-invoices:"))).toBe(false);
  });

  it("leaves out what a pack does not state", () => {
    expect(countryFacts(BARE)).toEqual(["Currency: JPY", "Prices are quoted with tax"]);
  });
});

describe("the e-invoice screen follows the store's country", () => {
  it("shows the symbol for Vietnam, not for Japan, and keeps it where the country is unknown", () => {
    expect(usesSymbols("VN", [VIETNAM, JAPAN])).toBe(true);
    expect(usesSymbols("JP", [VIETNAM, JAPAN])).toBe(false);
    expect(usesSymbols(null, [VIETNAM, JAPAN])).toBe(true);
    expect(usesSymbols("JP", undefined)).toBe(true);
  });
});

describe("step 1", () => {
  function mount(initial: string, vietnam = VIETNAM) {
    const [country, setCountry] = createSignal(initial);
    const [template, setTemplate] = createSignal(initial === "VN" ? STARTER : "");
    render(() => (
      <StepOne
        countries={[vietnam, JAPAN]}
        country={country()}
        onCountry={setCountry}
        name=""
        onName={() => undefined}
        brands={[]}
        brandId=""
        onBrand={() => undefined}
        stores={[]}
        template={template()}
        onTemplate={setTemplate}
      >
        {null}
      </StepOne>
    ));
    return { setCountry, template };
  }

  it("asks the country before the name", () => {
    mount("");
    const labels = screen.getAllByText(/^(Country|Name)/).map((node) => node.textContent);
    expect(labels[0]).toMatch(/^Country/);
  });

  it("offers a starter only where the pack states one, and lets it go when the country changes", () => {
    const { setCountry, template } = mount("VN");
    openPlaces(t("wizard.copyFrom"));
    expect(screen.getByRole("option", { name: /Vietnam starter/ })).toBeTruthy();
    expect(screen.getByTestId("country-facts").textContent).toContain("MST");
    setCountry("JP");
    expect(screen.queryByRole("option", { name: /Vietnam starter/ })).toBeNull();
    expect(template()).toBe("");
    expect(screen.getByTestId("country-facts").textContent).toContain("登録番号");
  });

  it("asks for an accountant, and names a rate the law grants for a time only for a country with one", () => {
    mount("VN");
    expect(screen.getByTestId("starter-notes").textContent).toBe(t("wizard.starterConfirm") + t("wizard.starterDatedRate"));
    cleanup();
    mount("VN", { ...VIETNAM, starter: { ...VIETNAM.starter, has_dated_rate: false } });
    expect(screen.getByTestId("starter-notes").textContent).toBe(t("wizard.starterConfirm"));
  });
});
