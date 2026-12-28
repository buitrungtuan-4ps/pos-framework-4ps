// Editing in the Settings area (UI standard v2, step 4.2; ADR-0323 decisions 1, 4 and 5): an owner
// or admin edits a one-field setting in place and saves it with `publish: false` at the place the
// bar names; a row the store has not received says "changed, not applied", old → new, and its revert
// makes the store resolve to what it runs again, without publishing.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { SettingDefinition } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import { setApplyScope } from "../src/lib/apply-scope";
import { editableInArea, revertSetting, startingValue, takesValue } from "../src/lib/settings-edit";
import { SettingsArea } from "../src/screens/SettingsArea";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const STORE_SCOPE = "SETTING_SCOPE_STORE";
const TENANT_SCOPE = "SETTING_SCOPE_TENANT";

function entry(key: string, value: SettingDefinition["default"], extra: Partial<SettingDefinition> = {}): SettingDefinition {
  const [node = "", field = ""] = key.split(".");
  return {
    setting_key: key,
    node,
    field,
    kind: typeof value === "boolean" ? "SETTING_KIND_BOOL" : "SETTING_KIND_INT",
    default: value,
    scopes: [TENANT_SCOPE, STORE_SCOPE],
    since: "0.14.1",
    ...extra,
  };
}

const BLIND = entry("shift.blind_close", false);
const FLOAT = entry("shift.opening_float_minor", 0, { min: 0, max: 1_000_000 });
const FLOOR = entry("shift.demo_count", 0, { min: 0, max: 9 });
const LIST = entry("order_channels.order_types", [] as never, { kind: "SETTING_KIND_ORDER_TYPES" });

describe("what the area edits", () => {
  it("edits one field of a known kind, and checks a value before the cloud does", () => {
    expect([BLIND, FLOAT, LIST].map(editableInArea)).toEqual([true, true, false]);
    expect(takesValue(FLOAT, 500)).toBe(true);
    expect(takesValue(FLOAT, 2_000_000)).toBe(false);
    expect(takesValue(FLOAT, 1.5)).toBe(false);
    expect(takesValue(BLIND, "yes" as never)).toBe(false);
  });

  it("starts from the value saved at the place, else what the store resolves to, else the default", () => {
    const place = { scope: STORE_SCOPE, scopeId: STORE.toLowerCase() } as const;
    const written = [{ setting_key: "shift.opening_float_minor", scope: STORE_SCOPE, scope_id: STORE, value: 700, update_time: "" }] as never;
    expect(startingValue(FLOAT, place, written, { setting_key: FLOAT.setting_key, value: 100 })).toBe(700);
    expect(startingValue(FLOAT, place, [], { setting_key: FLOAT.setting_key, value: 100 })).toBe(100);
    expect(startingValue(FLOAT, place, [], undefined)).toBe(0);
  });
});

describe("a revert", () => {
  function calls(resolvesTo: unknown) {
    return {
      unsaveSetting: vi.fn(async () => ({})),
      saveSetting: vi.fn(async () => ({})),
      effectiveSettings: vi.fn(async () => [{ setting_key: BLIND.setting_key, value: resolvesTo as boolean }]),
    };
  }
  const place = { scope: STORE_SCOPE, scopeId: STORE } as const;
  const saved = { scope: STORE_SCOPE, scopeId: STORE };

  it("clears the saved value when what is below it is what the store runs", async () => {
    const api = calls(false);
    await revertSetting(api, TENANT, STORE, BLIND, saved, place, false);
    expect(api.unsaveSetting).toHaveBeenCalledWith(TENANT, BLIND.setting_key, STORE_SCOPE, STORE);
    expect(api.saveSetting).not.toHaveBeenCalled();
  });

  it("saves what the store runs at that place when what is below it is not", async () => {
    const api = calls(true);
    await revertSetting(api, TENANT, STORE, BLIND, { scope: TENANT_SCOPE, scopeId: TENANT }, place, false);
    expect(api.unsaveSetting).toHaveBeenCalledWith(TENANT, BLIND.setting_key, TENANT_SCOPE, TENANT);
    expect(api.saveSetting).toHaveBeenCalledWith(TENANT, BLIND.setting_key, TENANT_SCOPE, TENANT, false);
  });

  it("saves what the store runs at the bar's place when a cleared value left it at the default", async () => {
    const api = calls(false);
    await revertSetting(api, TENANT, STORE, BLIND, null, place, true);
    expect(api.unsaveSetting).not.toHaveBeenCalled();
    expect(api.saveSetting).toHaveBeenCalledWith(TENANT, BLIND.setting_key, STORE_SCOPE, STORE, true);
  });
});

const api = vi.hoisted(() => ({
  settingsCatalogue: vi.fn(),
  listSettingValues: vi.fn(),
  effectiveSettings: vi.fn(),
  previewNode: vi.fn(),
  effectiveConfig: vi.fn(),
  listBrands: vi.fn(() => Promise.resolve([])),
  listStoreGroups: vi.fn(() => Promise.resolve([])),
}));
const saves = vi.hoisted(() => ({ saveSetting: vi.fn(), unsaveSetting: vi.fn() }));
vi.mock("../src/api/client", () => ({ api, ApiError: class ApiError extends Error {} }));
vi.mock("../src/api/settings-save", () => saves);

describe("the group page", () => {
  const original = window.matchMedia;
  beforeEach(() => {
    setLocale("en");
    selectTenant(TENANT, "Demo Pizza");
    selectStore(STORE, "Hà Nội");
    setApplyScope({ level: "store" });
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" } as never);
    window.matchMedia = ((query: string) => ({ matches: true, media: query, addEventListener: () => undefined, removeEventListener: () => undefined })) as never;
    api.settingsCatalogue.mockResolvedValue([BLIND, FLOAT, LIST]);
    api.listSettingValues.mockResolvedValue([]);
    // Saved On for the store, and the store still runs Off: pending.
    api.effectiveSettings.mockResolvedValue([
      { setting_key: BLIND.setting_key, value: true, scope: STORE_SCOPE, scope_id: STORE },
      { setting_key: FLOAT.setting_key, value: 0 },
    ]);
    api.previewNode.mockResolvedValue({ node: "settings", unchanged: false, diff: { shift: { blind_close: true } } });
    api.effectiveConfig.mockResolvedValue({ shift: { blind_close: false, opening_float_minor: 0 } });
    saves.saveSetting.mockResolvedValue({ stores: [{ store_id: STORE, outcome: "SETTING_PUBLISH_HELD" }] });
    saves.unsaveSetting.mockResolvedValue({ stores: [] });
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
    window.matchMedia = original;
  });

  function open() {
    const history = createMemoryHistory();
    history.set({ value: `/t/${TENANT}/settings?group=shift` });
    render(() => (
      <MemoryRouter history={history}>
        <Route path="/t/:tenant/settings" component={SettingsArea} />
      </MemoryRouter>
    ));
  }

  it("shows a saved, unapplied value as changed, old → new, and reverts it without publishing", async () => {
    open();
    const change = await waitFor(() => {
      const found = document.querySelector('[data-setting="shift.blind_close"] [data-setting-change]');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(change.textContent).toContain("Changed, not applied: Off → On");
    fireEvent.click(screen.getByRole("button", { name: "Revert" }));
    // Saved for the store, and the store runs Off: clear the store's value, then check what is below.
    await waitFor(() => expect(saves.unsaveSetting).toHaveBeenCalledWith(TENANT, BLIND.setting_key, STORE_SCOPE, STORE));
  });

  it("saves a number typed at the bar's place, without publishing", async () => {
    open();
    const field = await waitFor(() => {
      const found = document.querySelector('[data-setting="shift.opening_float_minor"] input[data-step="setSettingValue"]');
      expect(found).not.toBeNull();
      return found as HTMLInputElement;
    });
    fireEvent.input(field, { target: { value: "150000" } });
    const row = document.querySelector('[data-setting="shift.opening_float_minor"]') as HTMLElement;
    fireEvent.click(row.querySelector('[data-step="saveSetting"]') as HTMLElement);
    await waitFor(() =>
      expect(saves.saveSetting).toHaveBeenCalledWith(TENANT, FLOAT.setting_key, STORE_SCOPE, STORE, 150000),
    );
  });

  it("keeps a refused value and another row's typed one, and drops one typed for another place", async () => {
    // A refusal, then every read lands again with new objects.
    saves.saveSetting.mockRejectedValue(new Error("refused by the country's law"));
    api.settingsCatalogue.mockImplementation(() => Promise.resolve([{ ...BLIND }, { ...FLOAT }, { ...FLOOR }]));
    open();
    const input = (key: string) => document.querySelector<HTMLInputElement>(`[data-setting="${key}"] input[data-step="setSettingValue"]`);
    await waitFor(() => expect(input(FLOOR.setting_key)).not.toBeNull());
    fireEvent.input(input(FLOAT.setting_key)!, { target: { value: "150000" } });
    fireEvent.input(input(FLOOR.setting_key)!, { target: { value: "7" } });
    const reads = api.settingsCatalogue.mock.calls.length;
    fireEvent.click(document.querySelector(`[data-setting="${FLOAT.setting_key}"] [data-step="saveSetting"]`)!);
    await waitFor(() => expect(api.settingsCatalogue.mock.calls.length).toBeGreaterThan(reads));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(input(FLOAT.setting_key)?.value).toBe("150000");
    expect(input(FLOOR.setting_key)?.value).toBe("7");
    // Typed for this store, so not offered for every store.
    setApplyScope({ level: "all" });
    await waitFor(() => expect(input(FLOOR.setting_key)?.value).toBe("0"));
  });

  it("reads only, with a link to Shared settings, for a role without the bar", async () => {
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "v@example.test", name: "V", role: "viewer", status: "active" } as never);
    open();
    expect(await screen.findByText(/Only an owner or an admin changes settings here/)).toBeTruthy();
    expect(document.querySelector('[data-step="saveSetting"]')).toBeNull();
    expect(screen.getAllByText("Change in Shared settings").length).toBeGreaterThan(0);
  });
});
