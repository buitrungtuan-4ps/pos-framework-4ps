// "Checking each person's permissions" on People (ADR-0272): the tenant-wide count of stores that do
// not check each person's permissions yet, how many of them are ready, and the list of them. Fake
// stores only; the read names no person.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { TenantPermissionsReadiness } from "../src/api/schemas";
import { PermissionsRollout } from "../src/components/PermissionsRollout";
import { setLocale } from "../src/i18n";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const READY = "01STOREAAAAAAAAAAAAAAAAAAA";
const NOT_READY = "01STOREBBBBBBBBBBBBBBBBBBB";

const COUNT: TenantPermissionsReadiness = {
  stores: 3,
  not_checking: 2,
  ready: 1,
  not_checking_stores: [
    { store_id: READY, ready: true },
    { store_id: NOT_READY, ready: false },
  ],
};

const tenantPermissionsReadiness = vi.fn();
const permissionsReadiness = vi.fn();

vi.mock("../src/api/permissions-switch", () => ({
  tenantPermissionsReadiness: (...args: unknown[]) => tenantPermissionsReadiness(...args),
  enforcePermissions: vi.fn(),
  pausePermissions: vi.fn(),
}));

vi.mock("../src/api/client", () => ({
  api: {
    listStores: () =>
      Promise.resolve([
        { store_id: READY, name: "Fake Thảo Điền" },
        { store_id: NOT_READY, name: "Fake Lê Thánh Tôn" },
      ]),
    permissionsReadiness: (...args: unknown[]) => permissionsReadiness(...args),
  },
  ApiError: class ApiError extends Error {},
}));

describe("the stores not checking each person's permissions yet", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setLocale("en");
    tenantPermissionsReadiness.mockResolvedValue(COUNT);
    permissionsReadiness.mockReturnValue(new Promise(() => {}));
  });
  afterEach(() => {
    cleanup();
    setLocale("en");
  });

  it("counts them, says how many are ready, lists them by name and opens one's panel in place", async () => {
    render(() => <PermissionsRollout tenant={TENANT} />);
    await waitFor(() =>
      expect(
        screen.getByText(/2 of 3 stores do not check each person's permissions yet\. 1 is ready to move\./),
      ).toBeTruthy(),
    );
    expect(tenantPermissionsReadiness).toHaveBeenCalledWith(TENANT);
    expect(screen.getByRole("link", { name: "See the list" }).getAttribute("href")).toBe("#permissions-rollout-list");
    expect(screen.getByText("Fake Thảo Điền")).toBeTruthy();
    expect(screen.getByText("Ready to move")).toBeTruthy();
    expect(screen.getByText("Not ready")).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: "Open" })[1]!);
    expect(permissionsReadiness).toHaveBeenCalledWith(TENANT, NOT_READY);
  });

  it("says every store checks when none is left, in Vietnamese too", async () => {
    tenantPermissionsReadiness.mockResolvedValue({ stores: 4, not_checking: 0, ready: 0, not_checking_stores: [] });
    setLocale("vi");
    render(() => <PermissionsRollout tenant={TENANT} />);
    expect(await screen.findByText("Cả 4 cửa hàng đều đang kiểm tra quyền của từng người.")).toBeTruthy();
    expect(screen.queryByRole("link", { name: "Xem danh sách" })).toBeNull();
  });
});
