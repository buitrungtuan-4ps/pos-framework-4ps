// Shared settings' levels come from the register (ADR-0318, ADR-0323 decision 5): the picker offers
// every scope some setting takes, in the register's order, never a list of its own; a setting that
// cannot be held at the chosen level says so on its card; and for a role that sees the
// pending-changes bar, the bar's "Apply to" is the picker, narrowed to those levels (ADR-0262
// decision 4).

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Settings } from "../src/screens/Settings";
import { setLocale } from "../src/i18n";
import { offeredLevels, scopeChoices, storesIn } from "../src/lib/apply-scope";
import { barLevels, placeOf, scopeLabel, scopeLevels } from "../src/lib/setting-scopes";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza" };
const HANOI = { store_id: "01STOREAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT.id, brand_id: null, name: "Hà Nội", status: "active" as const, etag: "s1" };
const FIVE = [
  "SETTING_SCOPE_TENANT",
  "SETTING_SCOPE_BRAND",
  "SETTING_SCOPE_COUNTRY",
  "SETTING_SCOPE_STORE_GROUP",
  "SETTING_SCOPE_STORE",
] as const;

/** A choice setting the register's shape, taking `scopes`. */
function setting(key: string, scopes: readonly string[]) {
  return {
    setting_key: key,
    node: "example",
    field: key.split(".")[1],
    kind: "SETTING_KIND_CHOICE",
    values: ["EXAMPLE_ON", "EXAMPLE_OFF"],
    default: "EXAMPLE_ON",
    scopes,
    since: "0.14.1",
  };
}
const COUNTRY_ONLY = setting("example.country_only", ["SETTING_SCOPE_COUNTRY"]);
const STORE_ONLY = setting("example.store_only", ["SETTING_SCOPE_STORE"]);
const ALL_FIVE = setting("example.all_five", FIVE);

const settingsCatalogue = vi.fn();

vi.mock("../src/api/fleet-releases", () => ({ fleetReleases: () => Promise.resolve({ releases: [] }) }));
vi.mock("../src/api/client", () => ({
  api: {
    settingsCatalogue: () => settingsCatalogue(),
    listSettingValues: () => Promise.resolve([]),
    effectiveSettings: () => Promise.resolve([]),
    listStores: () => Promise.resolve([HANOI]),
    listBrands: () => Promise.resolve([]),
    listStoreGroups: () => Promise.resolve([]),
  },
  ApiError: class ApiError extends Error {},
}));

vi.mock("../src/api/country-scope", () => ({
  countryPlaces: () => Promise.resolve({ located: [{ store_id: HANOI.store_id, country_code: "VN" }], countries: ["VN"] }),
  applyCountryDefaults: () => Promise.resolve(null),
}));

function signInAs(role: "owner" | "ops") {
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role, status: "active" });
}

/** The labels the screen's own "Set for" offers, once the register has loaded. */
async function offered(): Promise<string[]> {
  const select = (await screen.findByLabelText(/^Set for/)) as HTMLSelectElement;
  await waitFor(() => expect(settingsCatalogue).toHaveBeenCalled());
  return [...select.options].map((option) => option.textContent ?? "");
}

describe("the levels a setting takes", () => {
  it("are every scope some setting takes, in the register's order", () => {
    expect(scopeLevels([COUNTRY_ONLY])).toEqual(["SETTING_SCOPE_COUNTRY"]);
    expect(scopeLevels([STORE_ONLY])).toEqual(["SETTING_SCOPE_STORE"]);
    expect(scopeLevels([ALL_FIVE])).toEqual(FIVE);
    // Each setting keeps its own order, so a narrow one listed first does not reorder the rest.
    expect(scopeLevels([STORE_ONLY, COUNTRY_ONLY, ALL_FIVE])).toEqual(FIVE);
    expect(scopeLevels([setting("a.b", ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"]), ALL_FIVE])).toEqual(FIVE);
    expect(scopeLevels([])).toEqual([]);
  });

  it("are named from the console's words, and a scope it has none for by its token", () => {
    setLocale("en");
    expect(FIVE.map(scopeLabel)).toEqual(["Every store", "One brand", "One country", "One store group", "One store"]);
    expect(scopeLabel("SETTING_SCOPE_REGION" as never)).toBe("SETTING_SCOPE_REGION");
  });

  it("map onto the bar's levels, and the bar's scope onto a place to write", () => {
    expect(barLevels(["SETTING_SCOPE_COUNTRY"])).toEqual(["country"]);
    expect(barLevels(["SETTING_SCOPE_STORE"])).toEqual(["store"]);
    expect(barLevels(FIVE)).toEqual(["all", "brand", "country", "group", "store"]);
    expect(placeOf({ level: "country", id: "VN" }, "x")).toEqual({ kind: "SETTING_SCOPE_COUNTRY", target: "VN" });
    expect(placeOf({ level: "store" }, "x")).toEqual({ kind: "SETTING_SCOPE_STORE", target: "x" });
    expect(placeOf({ level: "all" }, "x")).toEqual({ kind: "SETTING_SCOPE_TENANT", target: "" });
  });

  it("narrow the bar's choices, and a country is the stores whose published locale names it", () => {
    const words = { store: (name: string) => `S ${name}`, all: "All", brand: (n: string) => `B ${n}`, country: (c: string) => `C ${c}`, group: (n: string) => `G ${n}` };
    expect(scopeChoices("Hà Nội", [], [], words, ["VN"]).map((row) => row.value)).toEqual(["store", "all", "country:VN"]);
    expect(scopeChoices("Hà Nội", [], [], words, ["VN"], ["country"]).map((row) => row.value)).toEqual(["country:VN"]);
    expect(storesIn({ level: "country", id: "VN" }, "x", [HANOI], [], [{ store_id: HANOI.store_id, country_code: "VN" }])).toEqual([HANOI.store_id]);
    expect(storesIn({ level: "country", id: "JP" }, "x", [HANOI], [], [{ store_id: HANOI.store_id, country_code: "VN" }])).toEqual([]);
  });
});

describe("the screen's scope picker", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setLocale("en");
    selectTenant(TENANT.id, TENANT.name);
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("offers only the country for a register whose one setting takes only a country", async () => {
    signInAs("ops");
    settingsCatalogue.mockResolvedValue([COUNTRY_ONLY]);
    render(() => <Settings />);
    expect(await offered()).toEqual(["One country"]);
    expect(await screen.findByText("Choose one above to see and set its values.")).toBeTruthy();
  });

  it("offers only the store for a register whose one setting takes only a store", async () => {
    signInAs("ops");
    selectStore(HANOI.store_id, HANOI.name);
    settingsCatalogue.mockResolvedValue([STORE_ONLY]);
    render(() => <Settings />);
    expect(await offered()).toEqual(["One store"]);
    expect(await screen.findByText("example.store_only")).toBeTruthy();
    expect(screen.queryByText("This setting cannot be set at this level.")).toBeNull();
  });

  it("offers all five, widest first, and a setting that cannot be held here says so", async () => {
    signInAs("ops");
    selectStore(HANOI.store_id, HANOI.name);
    settingsCatalogue.mockResolvedValue([COUNTRY_ONLY, ALL_FIVE]);
    render(() => <Settings />);
    expect(await offered()).toEqual(["Every store", "One brand", "One country", "One store group", "One store"]);
    expect(await screen.findByText("This setting cannot be set at this level.")).toBeTruthy();
  });

  it("draws none of its own for a role that sees the bar, and narrows the bar while open", async () => {
    signInAs("owner");
    settingsCatalogue.mockResolvedValue([COUNTRY_ONLY, STORE_ONLY]);
    render(() => <Settings />);
    await waitFor(() => expect(offeredLevels()).toEqual(["country", "store"]));
    expect(screen.queryByLabelText(/^Set for/)).toBeNull();
    expect(screen.getByText(/^Choose where to set it in “Apply to” at the top\./)).toBeTruthy();
    cleanup();
    expect(offeredLevels()).toBeNull();
  });
});
