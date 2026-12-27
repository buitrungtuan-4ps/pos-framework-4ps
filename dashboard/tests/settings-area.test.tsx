// The Settings area's index (UI standard v2, step 4.1; ADR-0323): groups come from the register's
// key prefixes with no list in the console; each group counts what is not at its default and what a
// settings publish at the store would change; the search finds keys and labels, tone marks set
// aside; and a group opens beside the list on a wide screen, or as its own page on a narrow one.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { SettingDefinition } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import {
  countsOf,
  foldText,
  groupOf,
  groupSettings,
  matchingSettings,
  nonDefaultAtStore,
  nonDefaultWritten,
  pendingFromDiff,
  sameValue,
} from "../src/lib/settings-area";
import { readArea, SettingsArea } from "../src/screens/SettingsArea";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const WHEN = "2026-12-01T00:00:00Z";

/** A register entry: the node and field come from the key, as the register's do. */
function entry(key: string, value: SettingDefinition["default"]): SettingDefinition {
  const [node = "", field = ""] = key.split(".");
  return {
    setting_key: key,
    node,
    field,
    kind: typeof value === "boolean" ? "SETTING_KIND_BOOL" : "SETTING_KIND_INT",
    default: value,
    scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
    since: "0.14.1",
  };
}

// Out of order on purpose: shift, then session, then shift again.
const CATALOGUE = [
  entry("shift.blind_close", false),
  entry("session.idle_lock_seconds", 120),
  entry("shift.opening_float_minor", 0),
  entry("newnode.brand_new", true),
];

function shiftGroup() {
  const [shift] = groupSettings(CATALOGUE);
  if (shift === undefined) {
    throw new Error("no shift group");
  }
  return shift;
}

describe("the groups", () => {
  it("are the key prefixes, where the register first names each", () => {
    expect(groupOf("shift.blind_close")).toBe("shift");
    expect(groupOf("bare")).toBe("bare");
    expect(groupSettings(CATALOGUE).map((group) => group.prefix)).toEqual(["shift", "session", "newnode"]);
    expect(shiftGroup().settings.map((setting) => setting.setting_key)).toEqual([
      "shift.blind_close",
      "shift.opening_float_minor",
    ]);
  });
});

describe("the counts", () => {
  it("count a store's values that differ from the default", () => {
    const at = nonDefaultAtStore(CATALOGUE, [
      { setting_key: "shift.blind_close", value: true, scope: "SETTING_SCOPE_STORE", scope_id: STORE },
      { setting_key: "session.idle_lock_seconds", value: 120 },
      { setting_key: "shift.opening_float_minor", value: 50000, scope: "SETTING_SCOPE_TENANT", scope_id: TENANT },
    ]);
    expect([...at].sort()).toEqual(["shift.blind_close", "shift.opening_float_minor"]);
  });

  it("count, with no store, a value written anywhere that differs from the default", () => {
    const written = nonDefaultWritten(CATALOGUE, [
      { setting_key: "session.idle_lock_seconds", value: 120, scope: "SETTING_SCOPE_TENANT", scope_id: TENANT, update_time: WHEN },
      { setting_key: "shift.blind_close", value: true, scope: "SETTING_SCOPE_STORE", scope_id: STORE, update_time: WHEN },
      { setting_key: "gone.from_register", value: 1, scope: "SETTING_SCOPE_TENANT", scope_id: TENANT, update_time: WHEN },
    ]);
    expect([...written]).toEqual(["shift.blind_close"]);
  });

  it("read what is pending from the preview's merge patch, by node and field", () => {
    expect([...pendingFromDiff(CATALOGUE, { shift: { blind_close: true }, menu: { items: [] } })]).toEqual([
      "shift.blind_close",
    ]);
    // A field the patch clears is pending too, and a node it removes makes all its fields pending.
    expect([...pendingFromDiff(CATALOGUE, { shift: { opening_float_minor: null }, session: null })].sort()).toEqual([
      "session.idle_lock_seconds",
      "shift.opening_float_minor",
    ]);
    expect(pendingFromDiff(CATALOGUE, null).size).toBe(0);
  });

  it("are per group, and the pending one is unknown when it could not be read", () => {
    const nonDefault = new Set(["shift.blind_close", "session.idle_lock_seconds"]);
    expect(countsOf(shiftGroup(), nonDefault, new Set(["shift.opening_float_minor"]))).toEqual({ nonDefault: 1, pending: 1 });
    expect(countsOf(shiftGroup(), new Set(), null)).toEqual({ nonDefault: 0, pending: null });
  });

  it("compare values whatever order an object's keys came in", () => {
    expect(sameValue({ a: 1, b: [1, { c: 2, d: 3 }] }, { b: [1, { d: 3, c: 2 }], a: 1 })).toBe(true);
    expect(sameValue(["a", "b"], ["b", "a"])).toBe(false);
    expect(sameValue(undefined, null)).toBe(true);
  });
});

describe("the search", () => {
  const label = (setting: SettingDefinition) =>
    setting.setting_key === "shift.blind_close" ? "Đếm mù khi đóng ca" : setting.setting_key;
  const groupName = (prefix: string) => (prefix === "shift" ? "Ca và ngăn kéo tiền" : prefix);
  const keys = (query: string) =>
    matchingSettings(shiftGroup(), query, label, groupName).map((setting) => setting.setting_key);

  it("sets tone marks and «đ» aside", () => {
    expect(foldText("Hóa đơn ĐIỆN tử")).toBe("hoa don dien tu");
  });

  it("finds a setting by its label, its key or its group's name, every word", () => {
    expect(keys("dem mu")).toEqual(["shift.blind_close"]);
    expect(keys("opening float")).toEqual(["shift.opening_float_minor"]);
    expect(keys("shift.opening")).toEqual(["shift.opening_float_minor"]);
    expect(keys("ngan keo")).toEqual(["shift.blind_close", "shift.opening_float_minor"]);
    expect(keys("ngan keo mu")).toEqual(["shift.blind_close"]);
    expect(keys("   ")).toHaveLength(2);
    expect(keys("printer")).toEqual([]);
  });
});

describe("the read", () => {
  const calls = {
    settingsCatalogue: vi.fn(() => Promise.resolve(CATALOGUE)),
    listSettingValues: vi.fn(() => Promise.resolve([])),
    effectiveSettings: vi.fn(() => Promise.resolve([{ setting_key: "shift.blind_close", value: true }])),
    previewNode: vi.fn(() => Promise.resolve({ node: "settings", unchanged: false, diff: { shift: { blind_close: true } } })),
    effectiveConfig: vi.fn(() => Promise.resolve({ shift: { blind_close: false } })),
  };

  it("previews the settings node at the store in context", async () => {
    const read = await readArea(calls as never, TENANT, STORE);
    expect(calls.previewNode).toHaveBeenCalledWith(TENANT, STORE, "settings");
    expect([...(read.pending ?? [])]).toEqual(["shift.blind_close"]);
    expect(read.gap).toBeNull();
  });

  it("reads what the store runs from its published configuration, and each change old → new", async () => {
    const read = await readArea(calls as never, TENANT, STORE);
    // The saved value is On; the store still runs Off until a settings publish.
    expect(read.saved.get("shift.blind_close")?.value).toBe(true);
    expect(read.runs.get("shift.blind_close")).toBe(false);
    expect(read.runs.get("shift.opening_float_minor")).toBe(0);
    const change = read.changes.get("shift.blind_close");
    expect([change?.before, change?.after]).toEqual([false, true]);
  });

  it("says why the pending counts are missing: no store, or a refused preview", async () => {
    expect((await readArea(calls as never, TENANT, "")).gap).toBe("store");
    calls.previewNode.mockImplementationOnce(() => Promise.reject(new Error("403")));
    const refused = await readArea(calls as never, TENANT, STORE);
    expect(refused.pending).toBeNull();
    expect(refused.gap).toBe("unread");
    expect([...refused.nonDefault]).toEqual(["shift.blind_close"]);
  });
});

const api = vi.hoisted(() => ({
  settingsCatalogue: vi.fn(),
  listSettingValues: vi.fn(() => Promise.resolve([])),
  effectiveSettings: vi.fn(),
  previewNode: vi.fn(),
  effectiveConfig: vi.fn(() => Promise.resolve(null)),
  listBrands: vi.fn(() => Promise.resolve([])),
  listStoreGroups: vi.fn(() => Promise.resolve([])),
}));
vi.mock("../src/api/client", () => ({ api, ApiError: class ApiError extends Error {} }));

/** The media queries the area asked, newest last. */
let asked: string[] = [];

/**
 * Answers `matchMedia` as a screen whose list-and-detail query is `wide`, with the console's `lg`
 * token on the root as `app.css` puts it there (`token: false` leaves it off, as before the
 * stylesheet applies).
 */
function viewport(wide: boolean, token = true) {
  if (token) {
    document.documentElement.style.setProperty("--breakpoint-lg", "64rem");
  }
  window.matchMedia = ((query: string) => ({
    matches: (asked.push(query), wide),
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
}

function open(url: string) {
  const history = createMemoryHistory();
  history.set({ value: url });
  render(() => (
    <MemoryRouter history={history}>
      <Route path="/t/:tenant/settings" component={SettingsArea} />
    </MemoryRouter>
  ));
  return history;
}

describe("the index", () => {
  const original = window.matchMedia;
  beforeEach(() => {
    setLocale("en");
    selectTenant(TENANT, "Demo Pizza");
    selectStore(STORE, "Hà Nội");
    api.settingsCatalogue.mockResolvedValue(CATALOGUE);
    api.effectiveSettings.mockResolvedValue([
      { setting_key: "shift.blind_close", value: true, scope: "SETTING_SCOPE_STORE", scope_id: STORE },
      { setting_key: "shift.opening_float_minor", value: 50000, scope: "SETTING_SCOPE_TENANT", scope_id: TENANT },
      { setting_key: "session.idle_lock_seconds", value: 120 },
    ]);
    api.previewNode.mockResolvedValue({ node: "settings", unchanged: false, diff: { shift: { blind_close: true } } });
  });
  afterEach(() => {
    cleanup();
    window.matchMedia = original;
    document.documentElement.style.removeProperty("--breakpoint-lg");
    asked = [];
  });

  it("lists each group with what is not at its default and what is not applied", async () => {
    viewport(false);
    open(`/t/${TENANT}/settings`);
    const row = (await screen.findByText("Shifts and cash drawers")).closest("a");
    expect(row?.textContent).toContain("2 not at default");
    expect(row?.textContent).toContain("1 not applied");
    // A prefix the console has no words for shows the prefix.
    expect(screen.getByText("newnode")).toBeTruthy();
    // Narrow: the list is the page; no group is open.
    expect(document.querySelector("[data-settings-detail]")).toBeNull();
  });

  it("drills into a group on a narrow screen, with a way back", async () => {
    viewport(false);
    const history = open(`/t/${TENANT}/settings`);
    fireEvent.click(await screen.findByText("Shifts and cash drawers"));
    await waitFor(() => expect(document.querySelector('[data-settings-detail="shift"]')).not.toBeNull());
    expect(history.get()).toContain("group=shift");
    expect(document.querySelector("[data-settings-groups]")).toBeNull();
    expect(screen.getByText("Changed, not applied")).toBeTruthy();
    expect(screen.getAllByText("Change in Shared settings")[0]?.getAttribute("href")).toBe(`/t/${TENANT}/shared-settings`);
    fireEvent.click(screen.getByText("All groups"));
    await waitFor(() => expect(document.querySelector("[data-settings-groups]")).not.toBeNull());
  });

  it("shows the list beside the open group on a wide screen", async () => {
    viewport(true);
    open(`/t/${TENANT}/settings?group=session`);
    await waitFor(() => expect(document.querySelector('[data-settings-detail="session"]')).not.toBeNull());
    expect(document.querySelector("[data-settings-groups]")).not.toBeNull();
    expect(document.querySelector('[data-settings-group="session"]')?.getAttribute("aria-current")).toBe("page");
    expect(document.querySelector("[data-settings-back]")).toBeNull();
  });

  it("asks for the console's lg token and a fine pointer, not a width of its own", async () => {
    viewport(true);
    open(`/t/${TENANT}/settings`);
    await waitFor(() => expect(document.querySelector("[data-settings-detail]")).not.toBeNull());
    expect(asked).toContain("(min-width: 64rem) and (pointer: fine)");
  });

  it("puts the list beside a group when the lg token reads empty, asking no query", async () => {
    viewport(false, false);
    open(`/t/${TENANT}/settings?group=session`);
    await waitFor(() => expect(document.querySelector('[data-settings-detail="session"]')).not.toBeNull());
    expect(document.querySelector("[data-settings-groups]")).not.toBeNull();
    expect(asked).toEqual([]);
  });

  it("searches keys and labels, keeping only the groups that match", async () => {
    viewport(true);
    const history = open(`/t/${TENANT}/settings`);
    const search = await screen.findByLabelText(/Search settings/);
    fireEvent.input(search, { target: { value: "idle lock" } });
    await waitFor(() => expect(document.querySelectorAll("[data-settings-group]")).toHaveLength(1));
    expect(history.get()).toContain("q=idle");
    expect(document.querySelector('[data-settings-detail="session"]')).not.toBeNull();
    fireEvent.input(search, { target: { value: "nothing like this" } });
    expect(await screen.findByText("No setting matches “nothing like this”.")).toBeTruthy();
  });

  it("asks for a store before it counts what is not applied", async () => {
    viewport(false);
    selectStore("", "");
    api.previewNode.mockClear();
    open(`/t/${TENANT}/settings`);
    expect(await screen.findByText(/Choose a store in the top bar to see what is saved/)).toBeTruthy();
    expect(api.previewNode).not.toHaveBeenCalled();
  });
});
