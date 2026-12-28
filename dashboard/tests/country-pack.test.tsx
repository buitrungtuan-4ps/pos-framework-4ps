// Choosing a store's country fills its country pack in (pilot U2/M3).
//
// The pilot set Country = Vietnam on Store settings and published, and the store went out with no
// cash rounding and no quick-cash notes: only a second select, "Start from a country", applied the
// pack, and nobody saw it. Pinned here:
//
//   * on a store with nothing published, choosing the country fills every pack field, the 1,000 ₫
//     rounding and the notes among them, and says which;
//   * on a store that has published, choosing it fills only what is blank and keeps — and names —
//     what the store already has that the pack would set differently, so nothing is overwritten
//     silently;
//   * publishing a locale that names a new country writes the pack's settings (ADR-0183) where no
//     scope sets them, at the store's scope — so a store the new-store wizard created before it had
//     a country ends with Vietnam's 20,000 ₫ over/short — and keeps one the tenant set.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { StoreSettings } from "../src/screens/StoreSettings";
import {
  fillFromPack,
  fillSettings,
  FRAMEWORK_DEFAULTS,
  type PackFields,
} from "../src/lib/country-pack";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza Vietnam" };
const STORE = { id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Xuân Thủy" };

/** The Vietnam pack as `countries/vn` compiles it: 1,000 ₫ rounding and the notes a guest hands over. */
const VIETNAM = {
  code: "VN",
  display_name: "Vietnam",
  currency_code: "VND",
  default_language: "vi",
  decimal_separator: ",",
  group_separator: ".",
  digits_per_group: 3,
  default_retention_days: 365,
  prices_include_tax: false,
  cash_rounding_increment: 1000,
  cash_denominations: [10000, 20000, 50000, 100000, 200000, 500000],
  cash_count_denominations: [1000, 2000, 5000, 10000, 20000, 50000, 100000, 200000, 500000],
  setting_defaults: [{ setting_key: "shift.variance_reason_minor", value: 20000 }],
  receipt_required_sections: ["RECEIPT_SECTION_MODIFIERS"],
  tax_registration_label: "MST",
  timezone: "Asia/Ho_Chi_Minh",
  einvoice_symbols: true,
};

/** The Japan pack: yen, prices quoted with tax, no cash rounding. */
const JAPAN = {
  ...VIETNAM,
  code: "JP",
  display_name: "Japan",
  currency_code: "JPY",
  default_language: "ja",
  prices_include_tax: true,
  cash_rounding_increment: null,
  cash_denominations: [1000, 5000, 10000],
  cash_count_denominations: [1, 5, 10, 50, 100, 500, 1000, 5000, 10000],
  setting_defaults: [],
  receipt_required_sections: ["RECEIPT_SECTION_MODIFIERS"],
  tax_registration_label: "登録番号",
  timezone: "Asia/Tokyo",
  einvoice_symbols: false,
};

/** The reference pack people copy to write a country; never a place a store trades in. */
const REFERENCE = {
  ...VIETNAM,
  code: "ZZ",
  display_name: "Reference country",
  setting_defaults: [],
  receipt_required_sections: [],
  tax_registration_label: undefined,
  timezone: undefined,
  einvoice_symbols: false,
};

const VARIANCE = "shift.variance_reason_minor";

const effectiveConfig = vi.fn();
const effectiveSettings = vi.fn();
const saveSetting = vi.fn();
const publishSettings = vi.fn();
const toastOk = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listCountries: () => Promise.resolve([VIETNAM, JAPAN, REFERENCE]),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    configNodes: () => Promise.resolve({ current_version_id: null, nodes: [] }),
    publishLocale: () => Promise.resolve({}),
    effectiveSettings: (...args: unknown[]) => effectiveSettings(...args),
    publishSettings: (...args: unknown[]) => publishSettings(...args),
    publishStoreProfile: vi.fn(),
    publishRetention: vi.fn(),
  },
  ApiError: class ApiError extends Error {},
}));

vi.mock("../src/api/settings-save", () => ({
  saveSetting: (...args: unknown[]) => saveSetting(...args),
}));

vi.mock("../src/components/Toast", () => ({
  toast: { ok: (message: string) => toastOk(message), error: vi.fn() },
}));

function field(label: RegExp): string {
  return (screen.getByLabelText(label) as HTMLInputElement).value;
}

async function chooseVietnam() {
  render(() => <StoreSettings />);
  await waitFor(() => expect(screen.getByLabelText(/^Country/)).toBeTruthy());
  await waitFor(() => expect(effectiveConfig).toHaveBeenCalled());
  fireEvent.change(screen.getByLabelText(/^Country/), { target: { value: "VN" } });
}

describe("choosing the store's country", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  it("fills the pack into a store that has published nothing, and says what it filled", async () => {
    effectiveConfig.mockResolvedValue(null);
    await chooseVietnam();
    expect(field(/^Cash rounding/)).toBe("1000");
    expect(field(/^Quick-cash notes/)).toBe("10000, 20000, 50000, 100000, 200000, 500000");
    expect(field(/^Registration label/)).toBe("MST");
    expect(toastOk).toHaveBeenCalledWith(
      expect.stringMatching(/^Filled in from Vietnam's pack: .*Cash rounding.*Quick-cash notes/),
    );
  });

  it("fills only what is blank on a published store, and names what it kept", async () => {
    // The pilot's store: Vietnam recorded, rounding and notes never filled in, and a currency
    // somebody chose on purpose.
    effectiveConfig.mockResolvedValue({
      locale: {
        country_code: "VN",
        currency_code: "USD",
        timezone: "Asia/Ho_Chi_Minh",
        cutoff_hour: 4,
        cash_rounding_increment: null,
        cash_denominations: [],
      },
    });
    await chooseVietnam();
    await waitFor(() => expect(field(/^Cash rounding/)).toBe("1000"));
    expect(field(/^Currency/)).toBe("USD");
    expect(toastOk).toHaveBeenCalledWith(
      expect.stringMatching(/^Kept what this store already has for Currency/),
    );
  });
});

describe("moving a published Vietnamese store to Japan", () => {
  // ux-global #3: "Start from a country" with Japan left the timezone on Asia/Ho_Chi_Minh and the
  // tax ID label on "MST" — a Japanese business date and receipt built from Vietnam's.
  const publishedInVietnam = {
    locale: {
      country_code: "VN",
      currency_code: "VND",
      timezone: "Asia/Ho_Chi_Minh",
      cutoff_hour: 4,
      cash_rounding_increment: 1000,
      cash_denominations: [10000, 20000, 50000, 100000, 200000, 500000],
    },
    store_profile: { legal_name: "Fake Co", tax_registration_label: "MST" },
  };

  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  async function openOnVietnam() {
    effectiveConfig.mockResolvedValue(publishedInVietnam);
    render(() => <StoreSettings />);
    await waitFor(() => expect(field(/^Country/)).toBe("VN"));
  }

  it("takes Japan's timezone and tax ID label when filling every field from it", async () => {
    await openOnVietnam();
    fireEvent.change(screen.getByLabelText(/^Country/), { target: { value: "JP" } });
    fireEvent.click(screen.getByRole("button", { name: "Fill every field from this country" }));
    expect(field(/^Timezone/)).toBe("Asia/Tokyo");
    expect(field(/^Registration label/)).toBe("登録番号");
    expect(field(/^Currency/)).toBe("JPY");
  });

  it("replaces what came from Vietnam's pack when only the country is chosen", async () => {
    await openOnVietnam();
    fireEvent.change(screen.getByLabelText(/^Country/), { target: { value: "JP" } });
    expect(field(/^Timezone/)).toBe("Asia/Tokyo");
    expect(field(/^Registration label/)).toBe("登録番号");
  });

  it("keeps a tax ID label somebody typed", async () => {
    effectiveConfig.mockResolvedValue({
      ...publishedInVietnam,
      store_profile: { legal_name: "Fake Co", tax_registration_label: "T-No." },
    });
    render(() => <StoreSettings />);
    await waitFor(() => expect(field(/^Country/)).toBe("VN"));
    fireEvent.change(screen.getByLabelText(/^Country/), { target: { value: "JP" } });
    fireEvent.click(screen.getByRole("button", { name: "Fill every field from this country" }));
    expect(field(/^Registration label/)).toBe("T-No.");
  });

  it("offers one country picker, without the reference country outside development", async () => {
    vi.stubEnv("DEV", false);
    try {
      await openOnVietnam();
      const countryPickers = Array.from(document.querySelectorAll("select")).filter((select) =>
        Array.from(select.options).some((option) => option.value === "JP"),
      );
      expect(countryPickers).toHaveLength(1);
      const codes = Array.from((screen.getByLabelText(/^Country/) as HTMLSelectElement).options).map(
        (option) => option.value,
      );
      expect(codes).toContain("JP");
      expect(codes).not.toContain("ZZ");
    } finally {
      vi.unstubAllEnvs();
    }
  });
});

describe("publishing the store's country", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
    saveSetting.mockResolvedValue({ stores: [] });
    publishSettings.mockResolvedValue({ stores: [] });
  });
  afterEach(cleanup);

  const publish = () => fireEvent.click(screen.getByRole("button", { name: "Publish to store" }));

  it("writes the pack's settings into a store that had no country, at the store's scope", async () => {
    // The wizard's store: created, given the presets with no country, so the threshold is off.
    effectiveConfig.mockResolvedValue(null);
    effectiveSettings.mockResolvedValue([{ setting_key: VARIANCE, value: 0 }]);
    await chooseVietnam();
    publish();
    await waitFor(() =>
      // With the pack's country, so Shared settings says the value came from it (ADR-0183); saved
      // unpublished, then the store published once.
      expect(saveSetting).toHaveBeenCalledWith(TENANT.id, VARIANCE, "SETTING_SCOPE_STORE", STORE.id, 20000, undefined, "VN"),
    );
    await waitFor(() => expect(publishSettings).toHaveBeenCalledTimes(1));
    expect(publishSettings).toHaveBeenCalledWith(TENANT.id, STORE.id);
    expect(toastOk).toHaveBeenCalledWith(
      "Set from Vietnam's pack for this store: Reason for a large over or short = 20000. Change it in Shared settings.",
    );
  });

  it("keeps a value the tenant set, and says so", async () => {
    effectiveConfig.mockResolvedValue(null);
    effectiveSettings.mockResolvedValue([
      { setting_key: VARIANCE, value: 50000, scope: "SETTING_SCOPE_TENANT", scope_id: TENANT.id },
    ]);
    await chooseVietnam();
    publish();
    await waitFor(() =>
      expect(toastOk).toHaveBeenCalledWith(expect.stringMatching(/^Kept Reason for a large over or short/)),
    );
    expect(saveSetting).not.toHaveBeenCalled();
  });

  it("writes nothing when the published country is the one the store already had", async () => {
    effectiveConfig.mockResolvedValue({
      locale: { country_code: "VN", currency_code: "VND", timezone: "Asia/Ho_Chi_Minh", cutoff_hour: 4 },
    });
    effectiveSettings.mockResolvedValue([{ setting_key: VARIANCE, value: 0 }]);
    render(() => <StoreSettings />);
    await waitFor(() => expect(field(/^Country/)).toBe("VN"));
    publish();
    await waitFor(() =>
      expect(toastOk).toHaveBeenCalledWith(expect.stringMatching(/^Published locale settings/)),
    );
    expect(effectiveSettings).not.toHaveBeenCalled();
    expect(saveSetting).not.toHaveBeenCalled();
  });
});

describe("fillSettings", () => {
  const seeded = [{ setting_key: VARIANCE, value: 20000 }];

  it("fills a setting the store runs at its default, keeps one set otherwise, skips an equal one", () => {
    expect(fillSettings(seeded, [{ setting_key: VARIANCE, value: 0 }])).toEqual({ filled: seeded, kept: [] });
    const set = { setting_key: VARIANCE, value: 50000, scope: "SETTING_SCOPE_STORE", scope_id: STORE.id };
    expect(fillSettings(seeded, [set])).toEqual({ filled: [], kept: seeded });
    expect(fillSettings(seeded, [{ ...set, value: 20000 }])).toEqual({ filled: [], kept: [] });
  });
});

describe("fillFromPack", () => {
  const pack: PackFields = {
    currency: "VND",
    displayLanguage: "vi",
    pricesIncludeTax: false,
    rounding: "1000",
    notes: "10000, 20000",
    countNotes: "1000, 2000",
    timezone: "Asia/Ho_Chi_Minh",
    registrationLabel: "MST",
  };

  it("leaves a field someone set, even on a store that has published nothing", () => {
    const current = { ...FRAMEWORK_DEFAULTS, rounding: "500" };
    const fill = fillFromPack(current, pack, false);
    expect(fill.next.rounding).toBe("500");
    expect(fill.kept).toEqual(["rounding"]);
    expect(fill.filled).toEqual(["displayLanguage", "notes", "countNotes", "registrationLabel"]);
  });

  it("treats a published value as the store's answer, even when it is the framework default", () => {
    const current = { ...FRAMEWORK_DEFAULTS, pricesIncludeTax: false };
    const fill = fillFromPack(current, { ...pack, pricesIncludeTax: true }, true);
    expect(fill.next.pricesIncludeTax).toBe(false);
    expect(fill.kept).toContain("pricesIncludeTax");
  });

  it("never blanks a field from a pack that has no value for it", () => {
    const current = { ...FRAMEWORK_DEFAULTS, rounding: "1000" };
    const fill = fillFromPack(current, { ...pack, rounding: "" }, true);
    expect(fill.next.rounding).toBe("1000");
  });
});
