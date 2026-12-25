// A copy from another store stages what a write would apply at once (ADR-0262 decision 6, UX Phase
// 3): channels, tender, the menu its node names and its store-level settings. Nothing is written;
// the bar previews and applies each through the node's own route. A setting that needs a recorded
// confirmation is never staged, nor `permissions.enforced`, which a new store keeps on (ADR-0266).

import { afterEach, describe, expect, it, vi } from "vitest";

import type { SettingDefinition, WrittenSetting } from "../src/api/schemas";
import { type PendingApi, previewPair, publishPair } from "../src/lib/pending-calls";
import { clearStaged, stage, stagedFor } from "../src/lib/staged";
import { type CopyReadApi, stageCopy } from "../src/lib/store-template";

const SOURCE = "01SOURCEAAAAAAAAAAAAAAAAAA";
const TARGET = "01TARGETAAAAAAAAAAAAAAAAAA";

function written(setting_key: string, value: unknown, scope_id = SOURCE, scope = "SETTING_SCOPE_STORE"): WrittenSetting {
  return { setting_key, value, scope, scope_id, update_time: "2026-12-01T00:00:00Z" } as never;
}

function definition(setting_key: string, confirm?: string): SettingDefinition {
  return { setting_key, ...(confirm ? { confirm: { value: confirm, notice: "n" } } : {}) } as never;
}

function reads(): CopyReadApi {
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
  };
}

afterEach(() => clearStaged());

describe("a staged copy", () => {
  it("stages channels, tender, the menu and the source's own settings for the new store, and writes nothing", async () => {
    const nodes = await stageCopy(reads(), "01TENANT", SOURCE, TARGET, stage);
    expect(nodes).toEqual(["channels", "tender", "menu", "settings"]);
    const staged = Object.fromEntries(stagedFor(TARGET).map((row) => [row.node, row.args]));
    expect(staged["channels"]).toEqual({ enabled: ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_TAKEAWAY"] });
    expect(staged["tender"]).toEqual({ accepted: ["TENDER_CASH", "TENDER_CARD"] });
    expect(staged["menu"]).toEqual({ menu_id: "01MENUAAAAAAAAAAAAAAAAAAAA" });
    // Only the source's store-level values; never the switch a new store keeps on, nor a value
    // that needs somebody's recorded confirmation.
    expect(staged["settings"]).toEqual({ values: [{ setting_key: "shift.blind_close", value: false }] });
    expect(stagedFor(SOURCE)).toEqual([]);
  });

  it("stages nothing for what the source does not have", async () => {
    const api = { ...reads(), readChannels: async () => null, readTender: async () => null, configNodes: async () => ({ nodes: [] }), listSettingValues: async () => [] };
    expect(await stageCopy(api, "01TENANT", SOURCE, TARGET, stage)).toEqual([]);
  });
});

describe("staged settings in the bar", () => {
  function api(running: Record<string, unknown>) {
    const putSetting = vi.fn(async () => ({}));
    const fake = {
      effectiveSettings: async () => Object.entries(running).map(([setting_key, value]) => ({ setting_key, value })),
      // Nothing saved and not applied: the cloud's own preview of the node has nothing to say.
      previewNode: async () => ({ unchanged: true, diff: null }),
      putSetting,
    } as unknown as PendingApi;
    return { fake, putSetting };
  }

  it("are pending while a value differs from what the store runs, and apply at the store's own scope", async () => {
    stage({ node: "settings", storeId: TARGET, args: { values: [{ setting_key: "shift.blind_close", value: false }, { setting_key: "shift.opening_float_minor", value: 0 }] } });
    const { fake, putSetting } = api({ "shift.blind_close": true, "shift.opening_float_minor": 0 });
    expect(await previewPair(fake, "01TENANT", "settings", TARGET)).toEqual({ unchanged: false, diff: { "shift.blind_close": false } });
    await publishPair(fake, "01TENANT", "settings", TARGET);
    expect(putSetting).toHaveBeenCalledTimes(1);
    expect(putSetting).toHaveBeenCalledWith("01TENANT", "shift.blind_close", "SETTING_SCOPE_STORE", TARGET, false);
  });

  it("are not pending when nothing is staged or the store already runs them", async () => {
    const { fake } = api({ "shift.blind_close": false });
    expect((await previewPair(fake, "01TENANT", "settings", TARGET)).unchanged).toBe(true);
    stage({ node: "settings", storeId: TARGET, args: { values: [{ setting_key: "shift.blind_close", value: false }] } });
    expect((await previewPair(fake, "01TENANT", "settings", TARGET)).unchanged).toBe(true);
  });
});
