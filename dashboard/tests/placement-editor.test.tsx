// The placement editor drawer of the Menus sub-screen: it opens on the placement it was opened on,
// saves at the version it read, and recovers a stale write by closing and reloading.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "../src/api/client";
import type { MenuPlacement } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import { PlacementEditor } from "../src/screens/catalog/PlacementEditor";

const createPlacement = vi.fn();
const updatePlacement = vi.fn();
const toastError = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    createPlacement: (...args: unknown[]) => createPlacement(...args),
    updatePlacement: (...args: unknown[]) => updatePlacement(...args),
  },
  ApiError: class ApiError extends Error {
    constructor(
      readonly status: number,
      message: string,
    ) {
      super(message);
    }
    get isStale(): boolean {
      return this.status === 412;
    }
  },
}));

vi.mock("../src/components/Toast", () => ({
  toast: { ok: vi.fn(), error: (message: string) => toastError(message) },
}));

const TENANT = "01M2219TENANT0000000000000";
const MENU = "01M2219MENU000000000000000";
const ITEM = "01M2219ITEM000000000000000";

const PLACEMENT = {
  tenant_id: TENANT,
  menu_id: MENU,
  menu_item_id: ITEM,
  menu_section_id: null,
  available: true,
  prices: [{ sales_channel: "SALES_CHANNEL_DINE_IN", unit_price: { currency_code: "VND", amount_minor: 189_000 } }],
  etag: "3",
} as unknown as MenuPlacement;

function mount(placement: MenuPlacement | null) {
  const onClose = vi.fn();
  const onSaved = vi.fn(async () => undefined);
  render(() => (
    <PlacementEditor
      target={{ placement }}
      tenantId={TENANT}
      menuId={MENU}
      items={[{ menu_item_id: ITEM, name: "Margherita (demo)", name_translations: {} }]}
      sections={[]}
      currencies={["VND"]}
      busy={false}
      setBusy={() => undefined}
      onClose={onClose}
      onSaved={onSaved}
    />
  ));
  return { onClose, onSaved };
}

beforeEach(() => setLocale("en"));
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the placement editor", () => {
  it("saves the placement it opened on, at the version it read", async () => {
    updatePlacement.mockResolvedValue(undefined);
    const { onClose, onSaved } = mount(PLACEMENT);
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(1));
    // The editor shows the placement's windows (none here), so the save sends them back as they are.
    expect(updatePlacement).toHaveBeenCalledWith(TENANT, MENU, ITEM, "3", PLACEMENT.prices, true, null, []);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("asks for an item before adding a placement", () => {
    mount(null);
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    expect(toastError).toHaveBeenCalledTimes(1);
    expect(createPlacement).not.toHaveBeenCalled();
  });

  it("closes and reloads when the placement changed since it was read", async () => {
    updatePlacement.mockRejectedValue(new (ApiError as unknown as new (status: number, message: string) => Error)(412, "stale"));
    const { onClose, onSaved } = mount(PLACEMENT);
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(1));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(toastError).toHaveBeenCalledTimes(1);
  });

  it("keeps the drawer open on any other refusal", async () => {
    updatePlacement.mockRejectedValue(new (ApiError as unknown as new (status: number, message: string) => Error)(422, "no"));
    const { onClose, onSaved } = mount(PLACEMENT);
    fireEvent.click(screen.getByRole("button", { name: "Save placement" }));
    await waitFor(() => expect(toastError).toHaveBeenCalledTimes(1));
    expect(onClose).not.toHaveBeenCalled();
    expect(onSaved).not.toHaveBeenCalled();
  });
});
