// "Dành cho kỹ thuật viên" (UX Phase 2): the key and the setup files for the store in context, moved
// out of HQ's new-store wizard. The key is issued for this store only, shown once, and the files
// appear with it, already carrying it.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { StoreTechnician } from "../src/screens/StoreTechnician";
import { selectStore, selectTenant } from "../src/state/session";

const STORE = { store_id: "01M2219QK4T3W6Z0Y8FBQ2X5MV", tenant_id: "01M22190WCY5PS7KCA7ET7H679", brand_id: null, name: "Xuân Thủy (demo)", status: "active", etag: "s1" };
const createApiKey = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listStores: () => Promise.resolve([STORE]),
    createApiKey: (...args: unknown[]) => createApiKey(...args),
    getOtaRollout: () => Promise.resolve(null),
    listHostedRelease: () => Promise.resolve({ release: "", artifacts: [] }),
  },
  ApiError: class ApiError extends Error {},
}));

describe("For the technician", () => {
  beforeEach(() => {
    setLocale("vi");
    selectTenant(STORE.tenant_id, "Chuỗi (demo)");
    selectStore(STORE.store_id, STORE.name);
    createApiKey.mockResolvedValue({ id: "key-1", token: "pos_demo_not_a_real_secret" });
  });
  afterEach(() => {
    cleanup();
    selectStore("", "");
  });

  it("draws its title", () => {
    render(() => <StoreTechnician />);
    expect(screen.getByRole("heading", { name: t("nav.storeTechnician") })).toBeTruthy();
  });

  it("issues a key for this store and shows it once above the files", async () => {
    render(() => <StoreTechnician />);
    fireEvent.click(await screen.findByRole("button", { name: t("wizard.issueKey") }));
    expect(await screen.findByText("pos_demo_not_a_real_secret")).toBeTruthy();
    expect(createApiKey).toHaveBeenCalledWith(STORE.tenant_id, ["read_config", "relay_orders", "place_orders"], STORE.store_id);
    expect(screen.getByText(t("technician.keyOnce"))).toBeTruthy();
    expect(screen.getByText(t("wizard.step3"))).toBeTruthy();
  });
});
