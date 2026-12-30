// A copy from another store carries what a publish would apply at once (ADR-0262 decision 6): channels
// and tender are saved as the new store's drafts, its store-level settings with `publish: false`, and
// the menu waits in the page. Nothing is published. A setting that needs a recorded confirmation is
// never carried, nor `permissions.enforced`, which a new store keeps on (ADR-0266).

import { describe, expect, it, vi } from "vitest";

import type { SettingDefinition, WrittenSetting } from "../src/api/schemas";
import { type CopyApi, copySetup } from "../src/lib/store-template";

const SOURCE = "01SOURCEAAAAAAAAAAAAAAAAAA";
const TARGET = "01TARGETAAAAAAAAAAAAAAAAAA";

function written(setting_key: string, value: unknown, scope_id = SOURCE, scope = "SETTING_SCOPE_STORE"): WrittenSetting {
  return { setting_key, value, scope, scope_id, update_time: "2026-12-01T00:00:00Z" } as never;
}

function definition(setting_key: string, confirm?: string): SettingDefinition {
  return { setting_key, ...(confirm ? { confirm: { value: confirm, notice: "n" } } : {}) } as never;
}

function calls() {
  return {
    readChannels: async () => ({ enabled: ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_TAKEAWAY"] }),
    readTender: async () => ({ accepted: ["TENDER_CASH", "TENDER_CARD"] }),
    configNodes: async () => ({ nodes: [{ node: "menu", menu_id: "01MENUAAAAAAAAAAAAAAAAAAAA" }, { node: "tax" }] }),
    listSettingValues: async () => [
      written("shift.blind_close", false),
      written("permissions.enforced", false),
      written("shift.drawer_access", "DRAWER_ACCESS_ASSIGNED"),
      written("printing.receipt_language", "RECEIPT_LANGUAGE_EN", "01OTHERSTORE00000000000000"),
      written("session.idle_lock_seconds", 300, "01TENANT", "SETTING_SCOPE_TENANT"),
    ],
    settingsCatalogue: async () => [
      definition("shift.blind_close"),
      definition("permissions.enforced"),
      definition("shift.drawer_access", "DRAWER_ACCESS_ASSIGNED"),
      definition("printing.receipt_language"),
      definition("session.idle_lock_seconds"),
    ],
    saveNodeDraft: vi.fn(async () => ({})),
    saveSetting: vi.fn(async () => ({})),
    copyMenu: vi.fn(),
  } satisfies CopyApi;
}

describe("a copy's setup", () => {
  it("is saved for the new store and published nowhere", async () => {
    const api = calls();
    expect(await copySetup(api, "01TENANT", SOURCE, TARGET)).toEqual(["channels", "tender", "menu", "settings"]);
    expect(api.saveNodeDraft.mock.calls).toEqual([
      ["01TENANT", TARGET, "channels", { enabled: ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_TAKEAWAY"] }],
      ["01TENANT", TARGET, "tender", { accepted: ["TENDER_CASH", "TENDER_CARD"] }],
    ]);
    expect(api.copyMenu.mock.calls).toEqual([[TARGET, "01MENUAAAAAAAAAAAAAAAAAAAA"]]);
    // Only the source's store-level values; never the switch a new store keeps on, nor a value
    // that needs somebody's recorded confirmation.
    expect(api.saveSetting.mock.calls).toEqual([["01TENANT", "shift.blind_close", "SETTING_SCOPE_STORE", TARGET, false]]);
  });

  it("carries nothing for what the source does not have", async () => {
    const api = { ...calls(), readChannels: async () => null, readTender: async () => null, configNodes: async () => ({ nodes: [] }), listSettingValues: async () => [] };
    expect(await copySetup(api, "01TENANT", SOURCE, TARGET)).toEqual([]);
  });

  it("saves the rest when the cloud refuses one, and then says why", async () => {
    const api = calls();
    api.saveNodeDraft.mockRejectedValueOnce(new Error("that channel is not open here"));
    await expect(copySetup(api, "01TENANT", SOURCE, TARGET)).rejects.toThrow("that channel is not open here");
    expect(api.saveNodeDraft).toHaveBeenCalledTimes(2);
    expect(api.saveSetting).toHaveBeenCalledTimes(1);
  });
});
