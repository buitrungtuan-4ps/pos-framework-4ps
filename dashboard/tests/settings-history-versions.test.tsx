// One settings history with a "by version" view, and links both ways with the audit log
// (UI standard v2 step 4.4): a version opens onto the settings it changed and who saved each, a
// change and a version link into the audit log with its filters in the address, and the audit log
// reads them and links a setting's entry back.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import type { Component } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { Audit } from "../src/screens/Audit";
import { SettingsHistory } from "../src/screens/SettingsHistory";
import { MOVED, SCREENS } from "../src/state/screens";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01KSTOREQ1QQQQQQQQQQQQQQQQ";
const SLOT = `shift.blind_close SETTING_SCOPE_TENANT ${TENANT}`;

const WRITE = {
  id: "01KAUDIT000000000000000001",
  tenant_id: TENANT,
  actor_admin_id: "01ADMINAAAAAAAAAAAAAAAAAAA",
  actor_email: "lan@example.test",
  actor_role: "ADMIN",
  action: "setting.set",
  entity_type: "setting",
  entity_id: SLOT,
  before: { value: false },
  after: { value: true },
  request_id: null,
  // Audited just after the version its publish made, as the cloud does.
  at_ms: 2_001,
};

const api = vi.hoisted(() => ({
  listAudit: vi.fn(),
  listAuditPage: vi.fn(),
  listAdmins: vi.fn(),
  listStores: vi.fn(),
  listBrands: vi.fn(),
  listStoreGroups: vi.fn(),
  listCountries: vi.fn(),
  settingsCatalogue: vi.fn(),
  configVersions: vi.fn(),
  configVersionEffective: vi.fn(),
}));
vi.mock("../src/api/client", () => ({ api, ApiError: class ApiError extends Error {} }));

function at(url: string, path: string, page: Component) {
  const history = createMemoryHistory();
  history.set({ value: url });
  render(() => (
    <MemoryRouter history={history}>
      <Route path={path} component={page} />
    </MemoryRouter>
  ));
  return history;
}

beforeEach(() => {
  setLocale("en");
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
  selectTenant(TENANT, "Demo Pizza");
  selectStore(STORE, "Hà Nội");
  api.listAudit.mockResolvedValue([WRITE]);
  api.listAuditPage.mockResolvedValue({ items: [WRITE], total: 1 });
  api.listAdmins.mockResolvedValue([]);
  api.listStores.mockResolvedValue([]);
  api.listBrands.mockResolvedValue([]);
  api.listStoreGroups.mockResolvedValue([]);
  api.listCountries.mockResolvedValue([]);
  api.settingsCatalogue.mockResolvedValue([{ setting_key: "shift.blind_close", node: "shift", field: "blind_close" }]);
  api.configVersions.mockResolvedValue([
    { version_id: "V2", at_ms: 2_000, current: true },
    { version_id: "V1", at_ms: 500, current: false },
  ]);
  api.configVersionEffective.mockImplementation((_tenant: string, _store: string, version: string) =>
    Promise.resolve({ shift: { blind_close: version === "V2" } }),
  );
});

afterEach(() => {
  cleanup();
  setActingAdmin(null);
});

describe("the settings history by version", () => {
  it("opens a version onto the settings it changed, who saved each, and its audit window", async () => {
    at(`/t/${TENANT}/settings/history?view=versions`, "/t/:tenant/settings/history", SettingsHistory);
    const newest = await waitFor(() => {
      const row = document.querySelector('[data-version-row="V2"]');
      expect(row).toBeTruthy();
      return row as HTMLElement;
    });
    expect(newest.textContent).toContain(t("settingsHistory.versions.current"));
    expect(newest.querySelector("[data-version-audit]")?.getAttribute("href")).toBe(
      `/audit?tenant_id=${TENANT}&since_ms=2000`,
    );
    expect(document.querySelector('[data-version-row="V1"] [data-version-audit]')?.getAttribute("href")).toBe(
      `/audit?tenant_id=${TENANT}&since_ms=500&until_ms=1999`,
    );
    fireEvent.click(newest.querySelector("button") as HTMLButtonElement);
    const line = await waitFor(() => {
      const found = newest.querySelector('[data-version-change="shift.blind_close"]');
      expect(found).toBeTruthy();
      return found as HTMLElement;
    });
    expect(api.configVersionEffective).toHaveBeenCalledWith(TENANT, STORE, "V1");
    expect(line.textContent).toContain(`${t("settings.off")} → ${t("settings.on")}`);
    expect(line.textContent).toContain("lan@example.test");
  });

  it("switches between the two views in the address", async () => {
    const history = at(`/t/${TENANT}/settings/history`, "/t/:tenant/settings/history", SettingsHistory);
    await waitFor(() => expect(screen.getByTestId("settings-history")).toBeTruthy());
    expect(document.querySelector("[data-history-audit]")?.getAttribute("href")).toBe(
      `/audit?tenant_id=${TENANT}&entity_type=setting&entity_id=${encodeURIComponent(SLOT).replaceAll("%20", "+")}`,
    );
    fireEvent.click(screen.getByRole("tab", { name: t("settingsHistory.viewVersions") }));
    await waitFor(() => expect(history.get()).toContain("view=versions"));
    await waitFor(() => expect(screen.getByTestId("settings-versions")).toBeTruthy());
  });

  it("lives in the Settings area, and its old address still lands", () => {
    expect(SCREENS.settingsHistory.path).toBe("/settings/history");
    expect(MOVED["/settings-history"]).toBe("settingsHistory");
  });
});

describe("the audit log, linked from the history", () => {
  it("reads its filters from the address, says it is narrowed, and widens on request", async () => {
    at(`/audit?tenant_id=${TENANT}&entity_type=setting&entity_id=${encodeURIComponent(SLOT)}&since_ms=10`, "/audit", Audit);
    await waitFor(() =>
      expect(api.listAuditPage).toHaveBeenCalledWith(
        expect.objectContaining({ tenantId: TENANT, entityType: "setting", entityId: SLOT, sinceMs: 10 }),
        expect.anything(),
        "newest",
      ),
    );
    expect(document.querySelector("[data-audit-narrowed]")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("audit.widen") }));
    await waitFor(() => expect(document.querySelector("[data-audit-narrowed]")).toBeNull());
    expect(api.listAuditPage).toHaveBeenLastCalledWith(
      expect.not.objectContaining({ tenantId: TENANT }),
      expect.anything(),
      "newest",
    );
  });

  it("links a setting's entry back into the settings history", async () => {
    at("/audit", "/audit", Audit);
    fireEvent.click(await screen.findByRole("button", { name: t("audit.details") }));
    const link = await waitFor(() => {
      const found = document.querySelector("[data-audit-history]");
      expect(found).toBeTruthy();
      return found as HTMLElement;
    });
    expect(link.getAttribute("href")).toBe(`/t/${TENANT}/settings/history`);
  });
});
