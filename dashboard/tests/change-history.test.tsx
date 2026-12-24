// One change history (UX Phase 2): the audit trail and the settings history on one screen, as two
// tabs. The settings history keeps its filters, its undo and its own route.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { Audit } from "../src/screens/Audit";
import { SettingsHistory } from "../src/screens/SettingsHistory";
import { selectTenant, setActingAdmin } from "../src/state/session";

vi.mock("../src/api/client", () => ({
  api: {
    listAuditPage: () => Promise.resolve({ items: [], total: 0 }),
    listAdmins: () => Promise.resolve([]),
    listAudit: () => Promise.resolve([]),
    listStores: () => Promise.resolve([]),
    listBrands: () => Promise.resolve([]),
    listStoreGroups: () => Promise.resolve([]),
    settingsCatalogue: () => Promise.resolve({ items: [] }),
  },
  ApiError: class ApiError extends Error {},
}));

describe("the change history", () => {
  beforeEach(() => {
    setLocale("vi");
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Chuỗi (demo)");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("shows every change with its filters, and the settings with their undo on the next tab", async () => {
    render(() => <Audit />);
    expect(screen.getByRole("heading", { name: "Lịch sử thay đổi" })).toBeTruthy();
    expect(screen.getByLabelText(t("audit.filter.action"))).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: t("audit.viewSettings") }));
    await waitFor(() => expect(screen.getByText(t("settingsHistory.filterTitle"))).toBeTruthy());
    expect(screen.queryByLabelText(t("audit.filter.action"))).toBeNull();
  });

  it("keeps the settings history's own route, under its own title", () => {
    render(() => <SettingsHistory />);
    expect(screen.getByRole("heading", { name: t("settingsHistory.title") })).toBeTruthy();
    expect(screen.getByText(t("settingsHistory.filterTitle"))).toBeTruthy();
  });
});
