// Register settings in «Xem & áp dụng» (ADR-0323 decisions 3–6, ADR-0326): a `(settings, store)`
// pair is the cloud's own preview, applied with `POST /admin/settings/publish`; the review lists each
// setting old → new, grouped by the scope it is saved at, names who saved it, and offers "Apply this
// change", which publishes the stores the row is pending at and says what else that makes live.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { AuditEntry, SettingDefinition } from "../src/api/schemas";
import { type ReviewApi, SettingsReview } from "../src/components/pending/SettingsReview";
import { setLocale } from "../src/i18n";
import { type PendingApi, previewPair, publishPair } from "../src/lib/pending-calls";
import { authorOf, carriedWith, pendingSettingsAt, reviewGroups } from "../src/lib/pending-settings";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE_A = "01STOREAAAAAAAAAAAAAAAAAAA";
const STORE_B = "01STOREBBBBBBBBBBBBBBBBBBB";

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

const CATALOGUE = [entry("shift.blind_close", false), entry("shift.opening_float_minor", 0), entry("session.idle_lock_seconds", 120)];
const TENANT_SLOT = { scope: "SETTING_SCOPE_TENANT", scope_id: TENANT };

function audit(entity_id: string, action: string, after: unknown, at_ms: number, who = "owner@example.test"): AuditEntry {
  return {
    id: `a${at_ms}`,
    tenant_id: TENANT,
    actor_admin_id: "01ADMIN",
    actor_email: who,
    actor_role: "owner",
    action,
    entity_type: "setting",
    entity_id,
    before: null,
    after,
    request_id: null,
    at_ms,
  };
}

describe("what a settings publish would change", () => {
  it("is each setting the patch changes, old from what the store runs, new from the patch", () => {
    const rows = pendingSettingsAt(
      CATALOGUE,
      STORE_A,
      { shift: { blind_close: true, opening_float_minor: 0 } },
      { shift: { blind_close: false, opening_float_minor: 0 }, session: { idle_lock_seconds: 300 } },
      [{ setting_key: "shift.blind_close", value: true, ...TENANT_SLOT }],
    );
    // The float is in the patch at the value the store already runs, so it is not a change.
    expect(rows).toEqual([
      {
        setting: CATALOGUE[0],
        storeId: STORE_A,
        before: false,
        after: true,
        slot: { scope: "SETTING_SCOPE_TENANT", scopeId: TENANT },
      },
    ]);
  });

  it("returns a field or a node the patch removes to its default, with no slot", () => {
    const rows = pendingSettingsAt(CATALOGUE, STORE_A, { session: null }, { session: { idle_lock_seconds: 300 } }, []);
    expect(rows.map((row) => [row.setting.setting_key, row.before, row.after, row.slot])).toEqual([
      ["session.idle_lock_seconds", 300, 120, null],
    ]);
  });
});

describe("the review's rows", () => {
  const pending = [
    { setting: CATALOGUE[0]!, storeId: STORE_A, before: false, after: true, slot: { scope: "SETTING_SCOPE_TENANT", scopeId: TENANT } },
    { setting: CATALOGUE[0]!, storeId: STORE_B, before: false, after: true, slot: { scope: "SETTING_SCOPE_TENANT", scopeId: TENANT } },
    { setting: CATALOGUE[2]!, storeId: STORE_B, before: 120, after: 300, slot: { scope: "SETTING_SCOPE_STORE", scopeId: STORE_B } },
  ];
  const entries = [
    audit(`session.idle_lock_seconds SETTING_SCOPE_STORE ${STORE_B}`, "setting.set", { value: 300, published: false }, 30, "admin@example.test"),
    audit(`shift.blind_close SETTING_SCOPE_TENANT ${TENANT}`, "setting.set", { value: true, published: false, notice_confirmed: true }, 20),
    audit(`shift.blind_close SETTING_SCOPE_TENANT ${TENANT}`, "setting.set", { value: false }, 10, "older@example.test"),
  ];

  it("are grouped by the scope a value is saved at, one row per setting with every store it is pending at", () => {
    const groups = reviewGroups(pending, entries);
    expect(groups.map((group) => [group.slot?.scope, group.rows.map((row) => [row.setting.setting_key, row.stores])])).toEqual([
      ["SETTING_SCOPE_TENANT", [["shift.blind_close", [STORE_A, STORE_B]]]],
      ["SETTING_SCOPE_STORE", [["session.idle_lock_seconds", [STORE_B]]]],
    ]);
  });

  it("name the newest write of that slot, and whether its notice was confirmed", () => {
    expect(authorOf(entries, "shift.blind_close", { scope: "SETTING_SCOPE_TENANT", scopeId: TENANT.toLowerCase() })).toEqual({
      who: "owner@example.test",
      atMs: 20,
      noticeConfirmed: true,
    });
    expect(authorOf(entries, "shift.blind_close", { scope: "SETTING_SCOPE_STORE", scopeId: STORE_A })).toBeNull();
    expect(authorOf([audit(`shift.blind_close SETTING_SCOPE_STORE ${STORE_A}`, "setting.clear", { published: false }, 5)], "shift.blind_close", null)?.who).toBe(
      "owner@example.test",
    );
  });

  it("say what else applying one makes live: every other value pending at its stores", () => {
    const groups = reviewGroups(pending, entries);
    const [blind] = groups[0]!.rows;
    const [idle] = groups[1]!.rows;
    expect(carriedWith(blind!, groups).map((row) => row.setting.setting_key)).toEqual(["session.idle_lock_seconds"]);
    expect(carriedWith(idle!, groups).map((row) => row.setting.setting_key)).toEqual(["shift.blind_close"]);
  });
});

describe("the bar's settings pair", () => {
  function fake(report = { stores: [{ store_id: STORE_A, outcome: "SETTING_PUBLISH_APPLIED" }] }) {
    const previewNode = vi.fn(async () => ({ unchanged: false, diff: { shift: { blind_close: true } } }));
    const publishSettings = vi.fn(async () => report);
    const putSetting = vi.fn(async () => ({}));
    const api = { previewNode, publishSettings, putSetting, effectiveSettings: async () => [] } as unknown as PendingApi;
    return { api, previewNode, publishSettings, putSetting };
  }

  it("is the cloud's preview of the node when nothing is staged, and is applied by publishing the store", async () => {
    const { api, previewNode, publishSettings, putSetting } = fake();
    expect(await previewPair(api, TENANT, "settings", STORE_A)).toEqual({ unchanged: false, diff: { shift: { blind_close: true } } });
    expect(previewNode).toHaveBeenCalledWith(TENANT, STORE_A, "settings");
    await publishPair(api, TENANT, "settings", STORE_A);
    expect(publishSettings).toHaveBeenCalledWith(TENANT, STORE_A);
    expect(putSetting).not.toHaveBeenCalled();
  });

  it("is refused when the store's settings publish failed", async () => {
    const { api } = fake({ stores: [{ store_id: STORE_A, outcome: "SETTING_PUBLISH_FAILED" }] });
    await expect(publishPair(api, TENANT, "settings", STORE_A)).rejects.toThrow();
  });
});

describe("the review", () => {
  it("applies one change to every store it is pending at in one request", async () => {
    const api = calls();
    const stores = Array.from({ length: 200 }, (_, at) => `STORE${at}`);
    const same = (id: string) => id;
    render(() => <SettingsReview tenant={TENANT} stores={stores} names={{ store: same, brand: same, group: same }} onApplied={vi.fn()} calls={api} />);
    fireEvent.click(await screen.findByRole("button", { name: "Apply this change" }));
    await waitFor(() => expect(api.publishSettings).toHaveBeenCalled());
    expect(api.publishSettings.mock.calls).toEqual([[TENANT, stores]]);
  });

  beforeEach(() => setLocale("en"));
  afterEach(() => cleanup());

  function calls(): ReviewApi & { publishSettings: ReturnType<typeof vi.fn> } {
    let applied = false;
    return {
      settingsCatalogue: async () => CATALOGUE,
      previewNode: async () =>
        (applied ? { unchanged: true, diff: null } : { unchanged: false, diff: { shift: { blind_close: true } } }) as never,
      effectiveConfig: async () => ({ shift: { blind_close: false } }),
      effectiveSettings: async () => [{ setting_key: "shift.blind_close", value: true, ...TENANT_SLOT }],
      listAudit: async () => [audit(`shift.blind_close SETTING_SCOPE_TENANT ${TENANT}`, "setting.set", { value: true, published: false }, Date.now())],
      publishSettings: vi.fn(async (_tenant: string, stores: readonly string[]) => {
        applied = true;
        return { stores: stores.map((store_id) => ({ store_id, outcome: "SETTING_PUBLISH_APPLIED" })) };
      }),
    } as never;
  }

  it("lists a saved value old → new under its scope, with its author, and applies that one change", async () => {
    const api = calls();
    const onApplied = vi.fn();
    const names = { store: (id: string) => (id === STORE_A ? "Bến Thành (demo)" : id), brand: (id: string) => id, group: (id: string) => id };
    render(() => <SettingsReview tenant={TENANT} stores={[STORE_A]} names={names} onApplied={onApplied} calls={api} />);
    const row = await waitFor(() => {
      const found = document.querySelector('[data-pending-setting="shift.blind_close"]');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(screen.getByText("Saved for every store")).toBeTruthy();
    expect(row.textContent).toContain("Off → On");
    expect(row.textContent).toContain("Not applied at: Bến Thành (demo)");
    expect(row.textContent).toContain("Saved by owner@example.test");
    fireEvent.click(screen.getByRole("button", { name: "Apply this change" }));
    // Every store took it, so the setting is named as applied.
    await waitFor(() => expect(onApplied).toHaveBeenCalledWith(expect.stringMatching(/./u)));
    expect(api.publishSettings).toHaveBeenCalledWith(TENANT, [STORE_A]);
    await waitFor(() => expect(screen.getByText("No setting is saved and not applied any more.")).toBeTruthy());
  });
});
