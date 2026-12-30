// Shared settings, drawn from the register (ADR-0160 decisions 3 and 5).
//
// The screen has no code for any one setting, so what is pinned here is the contract that makes
// that safe:
//
//   * a register entry reaches the screen labelled from the console's own translations, in either
//     language — and an entry the console has no words for yet still appears, under its key, so a
//     cloud that has outrun the console does not lose a setting;
//   * **honour or hide**: for one store whose release is older than the setting's, the setting is
//     gone and one line says why; a store that has not reported a release is shown the setting with
//     a note, because unknown is not older; a wider scope keeps the setting and counts the stores
//     too old to honour it;
//   * a write names its scope and its id, and what comes back is shown per store, by name, with a
//     way to publish again to the ones that failed — "saved" alone would hide them;
//   * one store shows what it runs and which level that comes from;
//   * a role without `console.config.publish` is offered no write at all;
//   * a value whose entry carries `confirm` is saved only once its notice is ticked, and then
//     carries `notice_confirmed` (ADR-0169).

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "../src/api/client";
import { Settings } from "../src/screens/Settings";
import { setLocale } from "../src/i18n";
import { setApplyScope } from "../src/lib/apply-scope";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza Vietnam" };
const BRAND = {
  brand_id: "01BRANDAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.id,
  name: "Demo Pizza",
  status: "active",
  etag: "b1",
};
const [CURRENT, BEHIND, SILENT] = [
  {
    store_id: "01STOREAAAAAAAAAAAAAAAAAAA",
    tenant_id: TENANT.id,
    brand_id: BRAND.brand_id,
    name: "Bến Thành",
    status: "active",
    etag: "s1",
  },
  {
    store_id: "01STOREBBBBBBBBBBBBBBBBBBB",
    tenant_id: TENANT.id,
    brand_id: BRAND.brand_id,
    name: "Xuân Thủy",
    status: "active",
    etag: "s2",
  },
  {
    store_id: "01STORECCCCCCCCCCCCCCCCCCC",
    tenant_id: TENANT.id,
    brand_id: null,
    name: "Lê Thánh Tôn",
    status: "active",
    etag: "s3",
  },
] as const;
const STORES = [CURRENT, BEHIND, SILENT];
const GROUP = {
  group_id: "01GROUPAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.id,
  name: "Airport branches",
  status: "active",
  store_ids: [CURRENT.store_id, SILENT.store_id],
  etag: "g1",
};

const NO_SHIFT_SELLING = {
  setting_key: "shift.no_shift_selling",
  node: "shift",
  field: "no_shift_selling",
  kind: "SETTING_KIND_CHOICE",
  values: ["NO_SHIFT_SELLING_ALLOW", "NO_SHIFT_SELLING_REFUSE"],
  default: "NO_SHIFT_SELLING_ALLOW",
  preset: "NO_SHIFT_SELLING_REFUSE",
  scopes: [
    "SETTING_SCOPE_TENANT",
    "SETTING_SCOPE_BRAND",
    "SETTING_SCOPE_STORE_GROUP",
    "SETTING_SCOPE_STORE",
  ],
  since: "0.14.1",
};

/**
 * How many drawers a store keeps (ADR-0167): a store on an older release ignores it and keeps its one
 * drawer, so the console marks it as it marks every setting newer than a store (decision 7).
 */
const DRAWER_MODEL = {
  setting_key: "shift.drawer_model",
  node: "shift",
  field: "drawer_model",
  kind: "SETTING_KIND_CHOICE",
  values: ["DRAWER_MODEL_PER_STORE", "DRAWER_MODEL_PER_TERMINAL"],
  default: "DRAWER_MODEL_PER_STORE",
  preset: "DRAWER_MODEL_PER_TERMINAL",
  scopes: [
    "SETTING_SCOPE_TENANT",
    "SETTING_SCOPE_BRAND",
    "SETTING_SCOPE_STORE_GROUP",
    "SETTING_SCOPE_STORE",
  ],
  since: "0.14.1",
};

/** A setting from a newer cloud, which this console ships no translation for. */
const UNTRANSLATED = {
  setting_key: "printing.receipt_on_settle",
  node: "printing",
  field: "receipt_on_settle",
  kind: "SETTING_KIND_CHOICE",
  values: ["RECEIPT_ON_SETTLE_ALWAYS", "RECEIPT_ON_SETTLE_ASK"],
  default: "RECEIPT_ON_SETTLE_ALWAYS",
  scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
  since: "0.15.0",
};

/**
 * A whole number and a switch, in the shapes the catalogue gives them (ADR-0160 decision 9). The
 * register has neither yet, so these carry keys the console has no words for and fall back to them.
 */
const WAIT_SECONDS = {
  setting_key: "example.wait_seconds",
  node: "example",
  field: "wait_seconds",
  kind: "SETTING_KIND_INT",
  min: 0,
  max: 3600,
  unit: "SETTING_UNIT_SECONDS",
  default: 0,
  preset: 120,
  scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
  since: "0.14.1",
};
const PRINT_ON_SETTLE = {
  setting_key: "example.print_on_settle",
  node: "example",
  field: "print_on_settle",
  kind: "SETTING_KIND_BOOL",
  default: true,
  scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
  since: "0.14.1",
};

/**
 * A setting with a value that needs a recorded confirmation (ADR-0169), of its own so these tests
 * do not move with the register's. It carries a key the console has no words for, so its notice
 * falls back to the key, as a title does.
 */
const DRAWER_OWNER = {
  setting_key: "example.drawer_owner",
  node: "example",
  field: "drawer_owner",
  kind: "SETTING_KIND_CHOICE",
  values: ["OWNER_SHARED", "OWNER_ONE_PERSON"],
  default: "OWNER_SHARED",
  scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
  since: "0.14.1",
  confirm: { value: "OWNER_ONE_PERSON", notice: "settings.item.example.drawer_owner.confirm" },
};

/** Whether a drawer is one person's (ADR-0167 decision 9), as the register serves it (ADR-0169). */
const DRAWER_ACCESS = {
  setting_key: "shift.drawer_access",
  node: "shift",
  field: "drawer_access",
  kind: "SETTING_KIND_CHOICE",
  values: ["DRAWER_ACCESS_ASSIGNED", "DRAWER_ACCESS_SHARED"],
  default: "DRAWER_ACCESS_SHARED",
  scopes: [
    "SETTING_SCOPE_TENANT",
    "SETTING_SCOPE_BRAND",
    "SETTING_SCOPE_STORE_GROUP",
    "SETTING_SCOPE_STORE",
  ],
  since: "0.14.1",
  confirm: { value: "DRAWER_ACCESS_ASSIGNED", notice: "settings.item.shift.drawer_access.confirm" },
};

/** How far over or short a drawer may close before its close asks a reason (ADR-0167 decision 12). */
const VARIANCE_REASON = {
  setting_key: "shift.variance_reason_minor",
  node: "shift",
  field: "variance_reason_minor",
  kind: "SETTING_KIND_INT",
  min: 0,
  max: 1_000_000_000,
  unit: "SETTING_UNIT_MINOR_UNITS",
  default: 0,
  scopes: [
    "SETTING_SCOPE_TENANT",
    "SETTING_SCOPE_BRAND",
    "SETTING_SCOPE_STORE_GROUP",
    "SETTING_SCOPE_STORE",
  ],
  since: "0.14.1",
};

/** A reason in the tenant's list, valid for `applies_to`. */
const reasonCode = (applies_to: string[], active = true) => ({
  id: "01REASONAAAAAAAAAAAAAAAAAA",
  code: "WASTE",
  display_name: "Waste",
  applies_to,
  active,
  etag: "r1",
});

/** One store on the release that honours the setting, one behind it, and one that never said. */
const RELEASES = [
  { installed_version: "0.14.1", store_ids: [CURRENT.store_id] },
  { installed_version: "0.14.0", store_ids: [BEHIND.store_id] },
];

const settingsCatalogue = vi.fn();
const listSettingValues = vi.fn();
const effectiveSettings = vi.fn();
const putSetting = vi.fn();
const clearSetting = vi.fn();
const publishSettings = vi.fn();
const applySettingPresets = vi.fn();
const fleetReleases = vi.fn();
const permissionsReadiness = vi.fn();
const listReasonCodes = vi.fn();

vi.mock("../src/api/fleet-releases", () => ({ fleetReleases: () => fleetReleases() }));
vi.mock("../src/api/client", () => ({
  api: {
    settingsCatalogue: () => settingsCatalogue(),
    listSettingValues: (...args: unknown[]) => listSettingValues(...args),
    effectiveSettings: (...args: unknown[]) => effectiveSettings(...args),
    putSetting: (...args: unknown[]) => putSetting(...args),
    clearSetting: (...args: unknown[]) => clearSetting(...args),
    publishSettings: (...args: unknown[]) => publishSettings(...args),
    applySettingPresets: (...args: unknown[]) => applySettingPresets(...args),
    listStores: () => Promise.resolve(STORES),
    listBrands: () => Promise.resolve([BRAND]),
    listStoreGroups: () => Promise.resolve([GROUP]),
    permissionsReadiness: (...args: unknown[]) => permissionsReadiness(...args),
    listReasonCodes: (...args: unknown[]) => listReasonCodes(...args),
  },
  ApiError: class ApiError extends Error {
    readonly status: number;
    readonly canonical: string | null;
    readonly details: readonly { field: string; reason: string }[];
    constructor(
      status: number,
      message: string,
      canonical: string | null = null,
      details: readonly { field: string; reason: string }[] = [],
    ) {
      super(message);
      this.status = status;
      this.canonical = canonical;
      this.details = details;
    }
  },
}));

function signInAs(role: "owner" | "ops" | "viewer") {
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role, status: "active" });
}

async function mount() {
  render(() => <Settings />);
  await waitFor(() => expect(settingsCatalogue).toHaveBeenCalled());
}

/** The control whose accessible name starts with `label` (the kit puts a field's hint inside it). */
function control(label: string): HTMLSelectElement {
  return screen.getByLabelText(new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`)) as HTMLSelectElement;
}

/** The option labels of a select, as an operator reads them. */
function optionLabels(select: HTMLSelectElement): string[] {
  return [...select.options].map((option) => option.textContent ?? "");
}

describe("shared settings", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    setLocale("en");
    settingsCatalogue.mockResolvedValue([NO_SHIFT_SELLING]);
    listSettingValues.mockResolvedValue([]);
    effectiveSettings.mockResolvedValue([{ setting_key: NO_SHIFT_SELLING.setting_key, value: "NO_SHIFT_SELLING_ALLOW" }]);
    fleetReleases.mockResolvedValue({ releases: RELEASES });
    selectTenant(TENANT.id, TENANT.name);
    signInAs("owner");
  });
  afterEach(() => {
    cleanup();
    setLocale("en");
    setActingAdmin(null);
  });

  it("draws a setting from the register, in the console's own words", async () => {
    await mount();
    expect(await screen.findByText("Selling with no shift open")).toBeTruthy();
    expect(
      screen.getByText(
        "Whether a till may seat a table, start a counter order or take a payment while no shift is open.",
      ),
    ).toBeTruthy();
    expect(
      screen.getByText(
        "Default: Allow · New stores: Refuse until a shift is open · Honoured from release 0.14.1",
      ),
    ).toBeTruthy();
    // Opened on every store, since no store is in context, with nothing written there yet.
    expect(optionLabels(control("Value for every store"))).toEqual([
      "Not set here",
      "Allow",
      "Refuse until a shift is open",
    ]);
  });

  it("says the same in Vietnamese", async () => {
    setLocale("vi");
    await mount();
    expect(await screen.findByText("Bán khi chưa mở ca")).toBeTruthy();
    expect(optionLabels(control("Giá trị cho mọi cửa hàng"))).toEqual([
      "Chưa đặt ở đây",
      "Cho phép",
      "Từ chối cho đến khi mở ca",
    ]);
  });

  it("still draws a setting it has no words for, under its own key", async () => {
    // A register entry and its translations are all a new setting needs; until the translations
    // ship, the key and the tokens stand in rather than the setting going missing.
    settingsCatalogue.mockResolvedValue([NO_SHIFT_SELLING, UNTRANSLATED]);
    await mount();
    expect(await screen.findByText("printing.receipt_on_settle")).toBeTruthy();
    const selects = screen.getAllByLabelText(/^Value for every store/) as HTMLSelectElement[];
    expect(selects).toHaveLength(2);
    expect(optionLabels(selects[1]!)).toEqual([
      "Not set here",
      "RECEIPT_ON_SETTLE_ALWAYS",
      "RECEIPT_ON_SETTLE_ASK",
    ]);
  });

  it("hides a setting from a store whose release does not honour it, and says why", async () => {
    selectStore(BEHIND.store_id, BEHIND.name);
    await mount();
    expect(
      await screen.findByText(
        "Selling with no shift open is hidden for Xuân Thủy: it runs release 0.14.0, and this setting is honoured from 0.14.1.",
      ),
    ).toBeTruthy();
    // Hidden means hidden: no card, and nothing to set it with.
    expect(screen.queryByRole("heading", { name: "Selling with no shift open" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Save and publish" })).toBeNull();
  });

  it("shows it to a store that has not reported a release, with a note, because unknown is not older", async () => {
    selectStore(SILENT.store_id, SILENT.name);
    await mount();
    expect(await screen.findByRole("heading", { name: "Selling with no shift open" })).toBeTruthy();
    expect(
      screen.getByText(
        "Lê Thánh Tôn has not reported which release it runs, so it may not honour this yet. It is honoured from release 0.14.1.",
      ),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save and publish" })).toBeTruthy();
  });

  it("keeps the setting for a wider scope and counts the stores too old to honour it", async () => {
    await mount();
    expect(await screen.findByText("This reaches 3 stores.")).toBeTruthy();
    expect(
      screen.getByText(
        "1 of 3 stores here runs a release older than 0.14.1 and ignores this until it updates.",
      ),
    ).toBeTruthy();
    expect(screen.getByText("1 of 3 stores here has not reported which release it runs.")).toBeTruthy();
  });

  it("offers a drawer per till in its own words, and counts the stores that would keep one drawer", async () => {
    settingsCatalogue.mockResolvedValue([DRAWER_MODEL]);
    effectiveSettings.mockResolvedValue([
      { setting_key: DRAWER_MODEL.setting_key, value: "DRAWER_MODEL_PER_STORE" },
    ]);
    await mount();
    expect(await screen.findByText("Cash drawers")).toBeTruthy();
    expect(
      screen.getByText(
        "Default: One drawer for the store · New stores: A drawer for each till · Honoured from release 0.14.1",
      ),
    ).toBeTruthy();
    expect(optionLabels(control("Value for every store"))).toEqual([
      "Not set here",
      "One drawer for the store",
      "A drawer for each till",
    ]);
    // The store on 0.14.0 ignores the value and keeps its one drawer until it updates.
    expect(
      screen.getByText(
        "1 of 3 stores here runs a release older than 0.14.1 and ignores this until it updates.",
      ),
    ).toBeTruthy();
  });

  it("hides a drawer per till from a store too old to keep one, and says why", async () => {
    settingsCatalogue.mockResolvedValue([DRAWER_MODEL]);
    effectiveSettings.mockResolvedValue([
      { setting_key: DRAWER_MODEL.setting_key, value: "DRAWER_MODEL_PER_STORE" },
    ]);
    selectStore(BEHIND.store_id, BEHIND.name);
    await mount();
    expect(
      await screen.findByText(
        "Cash drawers is hidden for Xuân Thủy: it runs release 0.14.0, and this setting is honoured from 0.14.1.",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Cash drawers" })).toBeNull();
  });

  it("folds several hidden settings under one line that says how many and why", async () => {
    // ux-hq #4: a store on an old release drew one sentence per hidden setting, 29 of them stacked
    // above a screen with one setting left on it.
    settingsCatalogue.mockResolvedValue([NO_SHIFT_SELLING, DRAWER_MODEL]);
    selectStore(BEHIND.store_id, BEHIND.name);
    await mount();
    const folded = await screen.findByTestId("hidden-notices");
    expect(folded.tagName).toBe("DETAILS");
    expect((folded as HTMLDetailsElement).open).toBe(false);
    expect(
      screen.getByText("2 items are hidden until Xuân Thủy updates its software. Open to see which."),
    ).toBeTruthy();
    // The sentences are still there, one click away.
    expect(folded.querySelectorAll("li")).toHaveLength(2);
  });

  it("hides nothing when the fleet cannot be read, and says the releases are unknown", async () => {
    // The release notes are what a fleet outage costs. Treating every store as older would take
    // the whole screen away from an operator because a different read failed.
    fleetReleases.mockRejectedValue(new ApiError(503, "the fleet is unavailable"));
    selectStore(BEHIND.store_id, BEHIND.name);
    await mount();
    expect(await screen.findByRole("heading", { name: "Selling with no shift open" })).toBeTruthy();
    expect(
      screen.getByText(
        "Could not read which release each store runs, so every store counts as not having reported one: the fleet is unavailable",
      ),
    ).toBeTruthy();
  });

  it("shows one store what it runs and which level it comes from", async () => {
    effectiveSettings.mockResolvedValue([
      {
        setting_key: NO_SHIFT_SELLING.setting_key,
        value: "NO_SHIFT_SELLING_REFUSE",
        scope: "SETTING_SCOPE_BRAND",
        scope_id: BRAND.brand_id,
      },
    ]);
    selectStore(CURRENT.store_id, CURRENT.name);
    await mount();
    expect(
      await screen.findByText(
        "Bến Thành runs “Refuse until a shift is open”, set for the brand Demo Pizza.",
      ),
    ).toBeTruthy();
    expect(effectiveSettings).toHaveBeenCalledWith(TENANT.id, CURRENT.store_id);
  });

  it("writes a value for a brand, lists what every store did, and publishes again to the one that failed", async () => {
    putSetting.mockResolvedValue({
      stores: [
        { store_id: CURRENT.store_id, outcome: "SETTING_PUBLISH_APPLIED", config_version_id: "01VERSIONAAAAAAAAAAAAAAAAA" },
        { store_id: BEHIND.store_id, outcome: "SETTING_PUBLISH_FAILED" },
      ],
    });
    publishSettings.mockResolvedValue({
      stores: [{ store_id: BEHIND.store_id, outcome: "SETTING_PUBLISH_APPLIED", config_version_id: "01VERSIONBBBBBBBBBBBBBBBBB" }],
    });
    await mount();
    await screen.findByText("Selling with no shift open");

    // An owner sees the pending-changes bar, whose "Apply to" is this screen's scope (ADR-0262).
    expect(screen.queryByLabelText(/^Set for/)).toBeNull();
    setApplyScope({ level: "brand", id: BRAND.brand_id });
    expect(await screen.findByText("This reaches 2 stores.")).toBeTruthy();

    fireEvent.change(control(`Value for ${BRAND.name}`), {
      target: { value: "NO_SHIFT_SELLING_REFUSE" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save and publish" }));

    await waitFor(() =>
      expect(putSetting).toHaveBeenCalledWith(
        TENANT.id,
        NO_SHIFT_SELLING.setting_key,
        "SETTING_SCOPE_BRAND",
        BRAND.brand_id,
        "NO_SHIFT_SELLING_REFUSE",
      ),
    );
    expect(await screen.findByText("1 published, 0 unchanged, 1 failed.")).toBeTruthy();
    // Every store, by name — the failure as visible as the success.
    expect(screen.getByText(CURRENT.name)).toBeTruthy();
    expect(screen.getByText(BEHIND.name)).toBeTruthy();
    expect(screen.getByText("Failed")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Publish again to the stores that failed" }));
    await waitFor(() => expect(publishSettings).toHaveBeenCalledWith(TENANT.id, [BEHIND.store_id]));
    expect(await screen.findByText("2 published, 0 unchanged, 0 failed.")).toBeTruthy();
    expect(publishSettings).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("button", { name: "Publish again to the stores that failed" })).toBeNull();
  });

  it("clears a value written here, at the scope it was written", async () => {
    listSettingValues.mockResolvedValue([
      {
        setting_key: NO_SHIFT_SELLING.setting_key,
        scope: "SETTING_SCOPE_TENANT",
        scope_id: TENANT.id,
        value: "NO_SHIFT_SELLING_REFUSE",
        update_time: "2026-10-01T09:00:00Z",
      },
    ]);
    clearSetting.mockResolvedValue({ stores: [] });
    await mount();
    await screen.findByText("Selling with no shift open");
    // What is written is what the control shows, and there is nothing "not set" to choose.
    const select = control("Value for every store");
    await waitFor(() => expect(select.value).toBe("NO_SHIFT_SELLING_REFUSE"));
    expect(optionLabels(select)).toEqual(["Allow", "Refuse until a shift is open"]);

    fireEvent.click(screen.getByRole("button", { name: "Clear this value" }));
    await waitFor(() =>
      expect(clearSetting).toHaveBeenCalledWith(
        TENANT.id,
        NO_SHIFT_SELLING.setting_key,
        "SETTING_SCOPE_TENANT",
        TENANT.id,
      ),
    );
  });

  it("says a value a country pack wrote came from the pack, and one a person wrote when it was set", async () => {
    listSettingValues.mockResolvedValue([
      {
        setting_key: NO_SHIFT_SELLING.setting_key,
        scope: "SETTING_SCOPE_TENANT",
        scope_id: TENANT.id,
        value: "NO_SHIFT_SELLING_REFUSE",
        update_time: "2026-10-01T09:00:00Z",
        pack_country_code: "VN",
      },
    ]);
    await mount();
    expect(await screen.findByText("From the Vietnam pack.")).toBeTruthy();
    expect(screen.queryByText(/^Set here on /)).toBeNull();
    cleanup();

    setLocale("vi");
    await mount();
    expect(await screen.findByText("Lấy từ gói Việt Nam.")).toBeTruthy();
    cleanup();

    setLocale("en");
    listSettingValues.mockResolvedValue([
      {
        setting_key: NO_SHIFT_SELLING.setting_key,
        scope: "SETTING_SCOPE_TENANT",
        scope_id: TENANT.id,
        value: "NO_SHIFT_SELLING_REFUSE",
        update_time: "2026-10-01T09:00:00Z",
      },
    ]);
    await mount();
    expect(await screen.findByText(/^Set here on /)).toBeTruthy();
    expect(screen.queryByText(/pack\.$/)).toBeNull();
  });

  it("gives one store the new-store values it does not set itself, after asking", async () => {
    applySettingPresets.mockResolvedValue({
      applied: [NO_SHIFT_SELLING.setting_key],
      stores: [{ store_id: CURRENT.store_id, outcome: "SETTING_PUBLISH_APPLIED" }],
    });
    selectStore(CURRENT.store_id, CURRENT.name);
    await mount();
    fireEvent.click(await screen.findByRole("button", { name: "Give this store the new-store values" }));
    expect(
      screen.getByText(
        "This writes for Bến Thành itself, and publishes to the store straight away: “Selling with no shift open” set to “Refuse until a shift is open”.",
      ),
    ).toBeTruthy();
    expect(applySettingPresets).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(applySettingPresets).toHaveBeenCalledWith(TENANT.id, CURRENT.store_id));
    expect(await screen.findByText("Gave this store 1 new-store value.")).toBeTruthy();
  });

  it("says beside a variance limit that a reason list offering none for it asks nothing", async () => {
    // ADR-0167 decision 12: a store whose list offers no reason for a variance still closes, so a
    // limit above 0 asks nothing there, and the card says so where the limit is set.
    settingsCatalogue.mockResolvedValue([VARIANCE_REASON]);
    listReasonCodes.mockResolvedValue([
      reasonCode(["REASON_ACTION_VOID_LINE"]),
      reasonCode(["REASON_ACTION_CASH_VARIANCE"], false),
    ]);
    await mount();
    expect(await screen.findByText("Reason for a large over or short")).toBeTruthy();
    const notice = /so this limit asks nothing and every drawer closes as before/;
    expect(screen.queryByText(notice)).toBeNull();
    fireEvent.input(screen.getByLabelText(/^Value for every store/), {
      target: { value: "50000" },
    });
    expect(await screen.findByText(notice)).toBeTruthy();
    expect(listReasonCodes).toHaveBeenCalledWith(TENANT.id);
  });

  it("says nothing of a limit the reason list covers, nor where the tenant has no list", async () => {
    // A tenant with no list of its own runs the framework's, which offers two reasons for this.
    settingsCatalogue.mockResolvedValue([VARIANCE_REASON]);
    for (const list of [[reasonCode(["REASON_ACTION_CASH_VARIANCE"])], []]) {
      listReasonCodes.mockClear();
      listReasonCodes.mockResolvedValue(list);
      await mount();
      fireEvent.input(await screen.findByLabelText(/^Value for every store/), {
        target: { value: "50000" },
      });
      await waitFor(() => expect(listReasonCodes).toHaveBeenCalled());
      await new Promise((settled) => setTimeout(settled, 0));
      expect(screen.queryByText(/so this limit asks nothing/)).toBeNull();
      cleanup();
    }
  });

  it("draws a whole number as a field bounded by its range and named in its unit", async () => {
    settingsCatalogue.mockResolvedValue([WAIT_SECONDS]);
    putSetting.mockResolvedValue({ stores: [] });
    await mount();
    expect(await screen.findByText("example.wait_seconds")).toBeTruthy();
    expect(
      screen.getByText(
        "Default: 0 seconds · New stores: 120 seconds · Honoured from release 0.14.1",
      ),
    ).toBeTruthy();

    const field = screen.getByLabelText(/^Value for every store/) as HTMLInputElement;
    expect(field.type).toBe("number");
    expect(field.min).toBe("0");
    expect(field.max).toBe("3600");
    expect(field.value).toBe("");
    expect(field.placeholder).toBe("Not set here");
    expect(screen.getByText("From 0 seconds to 3,600 seconds.")).toBeTruthy();

    // A number outside the range is said beside the field, and nothing is sent.
    fireEvent.input(field, { target: { value: "3601" } });
    expect(
      screen.getByText("This takes a whole number from 0 seconds to 3,600 seconds."),
    ).toBeTruthy();
    const save = screen.getByRole("button", { name: "Save and publish" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    fireEvent.input(field, { target: { value: "90" } });
    expect(save.disabled).toBe(false);
    fireEvent.click(save);
    await waitFor(() =>
      expect(putSetting).toHaveBeenCalledWith(
        TENANT.id,
        WAIT_SECONDS.setting_key,
        "SETTING_SCOPE_TENANT",
        TENANT.id,
        90,
      ),
    );
  });

  // The opening float (ADR-0160 decision 2) counts money, in the store currency's minor unit,
  // which a tenant-wide value may reach in more than one currency. Named as such, in both languages.
  it("names the opening float in minor units, in the console's words", async () => {
    settingsCatalogue.mockResolvedValue([
      {
        setting_key: "shift.opening_float_minor",
        node: "shift",
        field: "opening_float_minor",
        kind: "SETTING_KIND_INT",
        min: 0,
        max: 1_000_000_000,
        unit: "SETTING_UNIT_MINOR_UNITS",
        default: 0,
        scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
        since: "0.14.1",
      },
    ]);
    await mount();
    expect(await screen.findByText("Opening float")).toBeTruthy();
    expect(
      screen.getByText("Default: 0 minor units · Honoured from release 0.14.1"),
    ).toBeTruthy();
    expect(screen.getByText("From 0 minor units to 1,000,000,000 minor units.")).toBeTruthy();

    cleanup();
    setLocale("vi");
    await mount();
    expect(await screen.findByText("Tiền đầu ca")).toBeTruthy();
    expect(
      screen.getByText("Mặc định: 0 đơn vị nhỏ nhất · Có hiệu lực từ phiên bản 0.14.1"),
    ).toBeTruthy();
  });

  // The archive interval (ADR-0160 decision 6) counts hours, a unit of its own, and starts at one:
  // no value switches backups off.
  it("names the backup interval in hours, in the console's words", async () => {
    settingsCatalogue.mockResolvedValue([
      {
        setting_key: "backup.interval_hours",
        node: "backup",
        field: "interval_hours",
        kind: "SETTING_KIND_INT",
        min: 1,
        max: 168,
        unit: "SETTING_UNIT_HOURS",
        default: 24,
        scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
        since: "0.14.1",
      },
    ]);
    await mount();
    expect(await screen.findByText("Backup interval")).toBeTruthy();
    expect(screen.getByText("Default: 24 hours · Honoured from release 0.14.1")).toBeTruthy();
    expect(screen.getByText("From 1 hour to 168 hours.")).toBeTruthy();

    cleanup();
    setLocale("vi");
    await mount();
    expect(await screen.findByText("Khoảng cách giữa các lần sao lưu")).toBeTruthy();
    expect(
      screen.getByText("Mặc định: 24 giờ · Có hiệu lực từ phiên bản 0.14.1"),
    ).toBeTruthy();
  });

  it("shows a whole number written here in its field, and in Vietnamese in its unit", async () => {
    settingsCatalogue.mockResolvedValue([WAIT_SECONDS]);
    listSettingValues.mockResolvedValue([
      {
        setting_key: WAIT_SECONDS.setting_key,
        scope: "SETTING_SCOPE_TENANT",
        scope_id: TENANT.id,
        value: 300,
        update_time: "2026-10-01T09:00:00Z",
      },
    ]);
    setLocale("vi");
    await mount();
    await screen.findByText("example.wait_seconds");
    expect((screen.getByLabelText(/^Giá trị cho mọi cửa hàng/) as HTMLInputElement).value).toBe(
      "300",
    );
    expect(
      screen.getByText("Mặc định: 0 giây · Cửa hàng mới: 120 giây · Có hiệu lực từ phiên bản 0.14.1"),
    ).toBeTruthy();
  });

  it("draws a switch, says which way it shows when nothing is set, and writes a boolean", async () => {
    settingsCatalogue.mockResolvedValue([PRINT_ON_SETTLE]);
    putSetting.mockResolvedValue({ stores: [] });
    await mount();
    await screen.findByText("example.print_on_settle");

    const toggle = screen.getByRole("switch", { name: "Value for every store" });
    // Nothing is written for every store, so it shows the default, and says that is what it shows.
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    expect(toggle.textContent).toContain("On");
    expect(screen.getByText("Not set here: the switch shows the default.")).toBeTruthy();
    const save = screen.getByRole("button", { name: "Save and publish" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(toggle.textContent).toContain("Off");
    expect(save.disabled).toBe(false);
    fireEvent.click(save);
    await waitFor(() =>
      expect(putSetting).toHaveBeenCalledWith(
        TENANT.id,
        PRINT_ON_SETTLE.setting_key,
        "SETTING_SCOPE_TENANT",
        TENANT.id,
        false,
      ),
    );
  });

  it("shows one store's switch the way the store runs it, and says so", async () => {
    settingsCatalogue.mockResolvedValue([PRINT_ON_SETTLE]);
    effectiveSettings.mockResolvedValue([
      {
        setting_key: PRINT_ON_SETTLE.setting_key,
        value: false,
        scope: "SETTING_SCOPE_TENANT",
        scope_id: TENANT.id,
      },
    ]);
    selectStore(CURRENT.store_id, CURRENT.name);
    await mount();
    expect(
      await screen.findByText("Bến Thành runs “Off”, set for every store."),
    ).toBeTruthy();
    const toggle = screen.getByRole("switch", { name: "Value for Bến Thành" });
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(
      screen.getByText("Not set for this store itself: the switch shows what it runs."),
    ).toBeTruthy();
  });

  it("lists what each role lacks under one store's enforcement switch, for a role that reads staff", async () => {
    const enforced = {
      setting_key: "permissions.enforced",
      node: "permissions",
      field: "enforced",
      kind: "SETTING_KIND_BOOL",
      default: false,
      preset: true,
      scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
      since: "0.14.1",
    };
    settingsCatalogue.mockResolvedValue([enforced]);
    effectiveSettings.mockResolvedValue([]);
    permissionsReadiness.mockResolvedValue({
      store_id: CURRENT.store_id,
      enforced: false,
      roles: [{ role_template_id: "01ROLEAAAAAAAAAAAAAAAAAAAA", name: "Cashier", people: 2, missing: [] }],
      people_without_role: 0,
      uncovered: [],
      without_approver: [],
      ready: true,
    });
    selectStore(CURRENT.store_id, CURRENT.name);
    await mount();
    expect(await screen.findByText("Before you turn this on")).toBeTruthy();
    expect(await screen.findByText("Cashier")).toBeTruthy();
    expect(permissionsReadiness).toHaveBeenCalledWith(TENANT.id, CURRENT.store_id);

    // Ops reads settings and not staff: it is told who can see the panel, and nothing is read.
    cleanup();
    permissionsReadiness.mockClear();
    signInAs("ops");
    await mount();
    expect(
      await screen.findByText(
        "An owner or an admin can see here what each role at this store does not grant.",
      ),
    ).toBeTruthy();
    expect(permissionsReadiness).not.toHaveBeenCalled();
  });

  it("asks for the notice before it saves the value that needs a confirmation, and sends it", async () => {
    settingsCatalogue.mockResolvedValue([DRAWER_OWNER]);
    putSetting.mockResolvedValue({ stores: [] });
    await mount();
    await screen.findByText("example.drawer_owner");
    const save = screen.getByRole("button", { name: "Save and publish" }) as HTMLButtonElement;

    fireEvent.change(control("Value for every store"), { target: { value: "OWNER_ONE_PERSON" } });
    const notice = screen.getByRole("checkbox", {
      name: /^settings\.item\.example\.drawer_owner\.confirm/,
    }) as HTMLInputElement;
    expect(notice.checked).toBe(false);
    // The scope the confirmation covers, on the same screen.
    expect(
      screen.getByText(
        "Your name and the time are recorded with this confirmation. It covers every store, and any store that joins later.",
      ),
    ).toBeTruthy();
    // Save waits for the tick, and says so.
    expect(save.disabled).toBe(true);
    expect(screen.getByText("Tick the confirmation above to save this value.")).toBeTruthy();

    fireEvent.click(notice);
    expect(save.disabled).toBe(false);
    expect(screen.queryByText("Tick the confirmation above to save this value.")).toBeNull();
    fireEvent.click(save);
    await waitFor(() =>
      expect(putSetting).toHaveBeenCalledWith(
        TENANT.id,
        DRAWER_OWNER.setting_key,
        "SETTING_SCOPE_TENANT",
        TENANT.id,
        "OWNER_ONE_PERSON",
        true,
      ),
    );
  });

  it("asks nothing for any other value, and a tick does not outlive the value it was for", async () => {
    settingsCatalogue.mockResolvedValue([DRAWER_OWNER]);
    putSetting.mockResolvedValue({ stores: [] });
    await mount();
    await screen.findByText("example.drawer_owner");
    const save = screen.getByRole("button", { name: "Save and publish" }) as HTMLButtonElement;

    fireEvent.change(control("Value for every store"), { target: { value: "OWNER_ONE_PERSON" } });
    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.change(control("Value for every store"), { target: { value: "OWNER_SHARED" } });
    expect(screen.queryByRole("checkbox")).toBeNull();
    expect(save.disabled).toBe(false);

    // Back to the value that needs one: the earlier tick is gone.
    fireEvent.change(control("Value for every store"), { target: { value: "OWNER_ONE_PERSON" } });
    expect((screen.getByRole("checkbox") as HTMLInputElement).checked).toBe(false);
    expect(save.disabled).toBe(true);

    fireEvent.change(control("Value for every store"), { target: { value: "OWNER_SHARED" } });
    fireEvent.click(save);
    await waitFor(() =>
      expect(putSetting).toHaveBeenCalledWith(
        TENANT.id,
        DRAWER_OWNER.setting_key,
        "SETTING_SCOPE_TENANT",
        TENANT.id,
        "OWNER_SHARED",
      ),
    );
  });

  it("asks for the notice in Vietnamese too", async () => {
    setLocale("vi");
    settingsCatalogue.mockResolvedValue([DRAWER_OWNER]);
    await mount();
    await screen.findByText("example.drawer_owner");
    fireEvent.change(control("Giá trị cho mọi cửa hàng"), { target: { value: "OWNER_ONE_PERSON" } });
    expect(screen.getByRole("checkbox")).toBeTruthy();
    expect(screen.getByText("Đánh dấu ô xác nhận ở trên để lưu giá trị này.")).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "Lưu và áp dụng" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("asks for the drawer notice in the console's words, naming the law in Vietnamese", async () => {
    settingsCatalogue.mockResolvedValue([DRAWER_ACCESS]);
    await mount();
    await screen.findByText("Who a drawer belongs to");
    fireEvent.change(control("Value for every store"), {
      target: { value: "DRAWER_ACCESS_ASSIGNED" },
    });
    expect(
      screen.getByRole("checkbox", {
        name: /^We have a lawful basis for recording which employee is accountable for a drawer/,
      }),
    ).toBeTruthy();
    cleanup();

    setLocale("vi");
    await mount();
    await screen.findByText("Người phụ trách ngăn kéo tiền");
    fireEvent.change(control("Giá trị cho mọi cửa hàng"), {
      target: { value: "DRAWER_ACCESS_ASSIGNED" },
    });
    expect(screen.getByRole("checkbox", { name: /Nghị định 13\/2023\/NĐ-CP/ })).toBeTruthy();
  });

  it("offers a role that cannot publish nothing to write with", async () => {
    signInAs("viewer");
    await mount();
    expect(await screen.findByText("Selling with no shift open")).toBeTruthy();
    expect(
      screen.getByText(
        "Your role can read these settings but not change them, because every change publishes to stores.",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Save and publish" })).toBeNull();
    expect(screen.queryByLabelText(/^Value for/)).toBeNull();
    expect(screen.getByText("Not set here")).toBeTruthy();
  });
});
