// Shared settings' Country scope (ADR-0318): a value is written for a country by its code, the
// picker says how many stores it reaches, a store says when it runs its country's value, and a
// country's pack is written only after a preview.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Settings } from "../src/screens/Settings";
import { setLocale } from "../src/i18n";
import { setApplyScope } from "../src/lib/apply-scope";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza" };
const [HANOI, TOKYO] = [
  { store_id: "01STOREAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT.id, brand_id: null, name: "Hà Nội", status: "active", etag: "s1" },
  { store_id: "01STOREBBBBBBBBBBBBBBBBBBB", tenant_id: TENANT.id, brand_id: null, name: "Tokyo", status: "active", etag: "s2" },
];
const NO_SHIFT_SELLING = {
  setting_key: "shift.no_shift_selling",
  node: "shift",
  field: "no_shift_selling",
  kind: "SETTING_KIND_CHOICE",
  values: ["NO_SHIFT_SELLING_ALLOW", "NO_SHIFT_SELLING_REFUSE"],
  default: "NO_SHIFT_SELLING_ALLOW",
  scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_BRAND", "SETTING_SCOPE_COUNTRY", "SETTING_SCOPE_STORE_GROUP", "SETTING_SCOPE_STORE"],
  since: "0.14.1",
};

const putSetting = vi.fn();
const effectiveSettings = vi.fn();
const applyCountryDefaults = vi.fn();

vi.mock("../src/api/fleet-releases", () => ({ fleetReleases: () => Promise.resolve({ releases: [] }) }));
vi.mock("../src/api/client", () => ({
  api: {
    settingsCatalogue: () => Promise.resolve([NO_SHIFT_SELLING]),
    listSettingValues: () => Promise.resolve([]),
    effectiveSettings: (...args: unknown[]) => effectiveSettings(...args),
    putSetting: (...args: unknown[]) => putSetting(...args),
    listStores: () => Promise.resolve([HANOI, TOKYO]),
    listBrands: () => Promise.resolve([]),
    listStoreGroups: () => Promise.resolve([]),
  },
  ApiError: class ApiError extends Error {},
}));

vi.mock("../src/api/country-scope", () => ({
  countryPlaces: () =>
    Promise.resolve({
      located: [
        { store_id: HANOI.store_id, country_code: "VN" },
        { store_id: TOKYO.store_id, country_code: "JP" },
      ],
      countries: ["IN", "JP", "VN"],
    }),
  applyCountryDefaults: (...args: unknown[]) => applyCountryDefaults(...args),
}));

/** The control whose accessible name starts with `label`. */
function control(label: string): HTMLSelectElement {
  return screen.getByLabelText(new RegExp(`^${label}`)) as HTMLSelectElement;
}

async function chooseVietnam() {
  render(() => <Settings />);
  await screen.findByText("Selling with no shift open");
  // An owner picks the country in the pending-changes bar's "Apply to" (ADR-0262 decision 4).
  setApplyScope({ level: "country", id: "VN" });
}

describe("the country scope", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    setLocale("en");
    selectTenant(TENANT.id, TENANT.name);
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("writes a value for a country by its code and says how many stores it reaches", async () => {
    putSetting.mockResolvedValue({ stores: [{ store_id: HANOI.store_id, outcome: "SETTING_PUBLISH_APPLIED" }] });
    await chooseVietnam();
    expect(await screen.findByText("This reaches 1 store.")).toBeTruthy();
    fireEvent.change(control("Value for Vietnam"), { target: { value: "NO_SHIFT_SELLING_REFUSE" } });
    fireEvent.click(screen.getByRole("button", { name: "Save and publish" }));
    await waitFor(() =>
      expect(putSetting).toHaveBeenCalledWith(
        TENANT.id,
        NO_SHIFT_SELLING.setting_key,
        "SETTING_SCOPE_COUNTRY",
        "VN",
        "NO_SHIFT_SELLING_REFUSE",
      ),
    );
  });

  it("writes the country's pack only after a preview of what and where", async () => {
    applyCountryDefaults.mockImplementation((_tenant: string, _country: string, dryRun: boolean) =>
      Promise.resolve({
        country_code: "VN",
        applied: [NO_SHIFT_SELLING.setting_key],
        kept: [],
        not_written: [],
        reached_store_ids: [HANOI.store_id],
        stores: dryRun ? [] : [{ store_id: HANOI.store_id, outcome: "SETTING_PUBLISH_APPLIED" }],
      }),
    );
    await chooseVietnam();
    fireEvent.click(await screen.findByRole("button", { name: "Use the Vietnam pack's values" }));
    expect(
      await screen.findByText(
        "This writes for Vietnam and publishes to its 1 store straight away: Selling with no shift open.",
      ),
    ).toBeTruthy();
    expect(applyCountryDefaults).toHaveBeenCalledWith(TENANT.id, "VN", true);
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(applyCountryDefaults).toHaveBeenCalledWith(TENANT.id, "VN", false));
    expect(await screen.findByText("Wrote 1 value from the pack.")).toBeTruthy();
  });

  it("tells one store it runs its country's value", async () => {
    effectiveSettings.mockResolvedValue([
      { setting_key: NO_SHIFT_SELLING.setting_key, value: "NO_SHIFT_SELLING_REFUSE", scope: "SETTING_SCOPE_COUNTRY", scope_id: "VN" },
    ]);
    selectStore(HANOI.store_id, HANOI.name);
    render(() => <Settings />);
    expect(await screen.findByText("Hà Nội runs “Refuse until a shift is open”, set for Vietnam.")).toBeTruthy();
  });
});
