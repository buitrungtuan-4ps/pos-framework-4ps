// A form somebody else's save has overtaken can still be saved (ADR-0094).
//
// The refusal reloaded the list and left the open form on the version it had been opened at, so
// "check and try again" was refused every time until the form was closed and typed again. Pinned:
//
//   * the second save carries the version the row has now, whatever the first one carried;
//   * what was typed stays, a field nobody typed in shows what the other person saved, and the
//     message names both, so saving over a colleague is a decision;
//   * a confirmation refused the same way says so in the dialog, and confirming again goes through.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { StoreGroups } from "../src/screens/StoreGroups";
import { Stores } from "../src/screens/Stores";
import { selectTenant } from "../src/state/session";

const TENANT = { tenant_id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza Vietnam", status: "active", etag: "t1" };
const BRANDS = [
  { brand_id: "01M221CCCCCCCCCCCCCCCCCCCC", name: "Demo Pizza", status: "active", etag: "b1" },
  { brand_id: "01M221DDDDDDDDDDDDDDDDDDDD", name: "Demo Pasta", status: "active", etag: "b1" },
];
const STORE = { store_id: "01M221BB8BB5SESQDB895SJHJS", name: "Le Thanh Ton", brand_id: BRANDS[0]!.brand_id, status: "active", etag: "v1" };
const GROUP = { group_id: "01GROUPAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT.tenant_id, name: "Airport", status: "active", store_ids: [] as string[], etag: "g1" };

const listStores = vi.fn();
const listStoreGroups = vi.fn();
const updateStore = vi.fn();
const setStoreGroupMembers = vi.fn();

vi.mock("../src/api/client", async (original) => ({
  ApiError: (await original<typeof import("../src/api/client")>()).ApiError,
  api: {
    listStores: () => listStores(),
    listStoresPage: () => listStores().then((items: unknown[]) => ({ items, total: items.length, limit: 12, offset: 0 })),
    listBrands: () => Promise.resolve(BRANDS),
    listTenants: () => Promise.resolve([TENANT]),
    listStoreGroups: () => listStoreGroups(),
    updateStore: (...args: unknown[]) => updateStore(...args),
    setStoreGroupMembers: (...args: unknown[]) => setStoreGroupMembers(...args),
  },
}));

const { ApiError } = await import("../src/api/client");
const stale = () => new ApiError(412, "version mismatch", "FAILED_PRECONDITION");

/** The store's row, and one act of its menu. */
async function rowAct(name: string, act: string) {
  const row = (await screen.findByText(name)).closest("tr")!;
  fireEvent.click(within(row).getByRole("button", { name: "Actions" }));
  fireEvent.click(within(row).getByRole("button", { name: act }));
}

const press = (name: string) => fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name }));

function mountStores() {
  render(() => (
    <MemoryRouter>
      <Route path="/" component={Stores} />
    </MemoryRouter>
  ));
}

describe("a form overtaken by somebody else's save", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    listStores.mockResolvedValue([STORE]);
    listStoreGroups.mockResolvedValue([GROUP]);
    selectTenant(TENANT.tenant_id, TENANT.name);
  });
  afterEach(cleanup);

  it("keeps what was typed, shows what was not, says both, and saves at the new version", async () => {
    updateStore.mockRejectedValueOnce(stale()).mockResolvedValue(undefined);
    mountStores();
    await rowAct(STORE.name, "Edit");
    const field = within(screen.getByRole("dialog")).getByRole("textbox") as HTMLInputElement;
    fireEvent.input(field, { target: { value: "Thao Dien" } });

    listStores.mockResolvedValue([{ ...STORE, name: "Le Thanh Ton 2", brand_id: BRANDS[1]!.brand_id, etag: "v2" }]);
    press("Save");
    const said = (await within(screen.getByRole("dialog")).findByRole("alert")).textContent;
    expect(said).toContain("They changed, and the form now shows: Brand (now “Demo Pasta”).");
    expect(said).toContain("You both changed: Name (now “Le Thanh Ton 2”).");
    expect(field.value).toBe("Thao Dien");

    press("Save");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(updateStore.mock.calls.map((call) => [call[2], call[3]])).toEqual([
      [{ name: "Thao Dien", status: "active", brandId: BRANDS[0]!.brand_id }, "v1"],
      [{ name: "Thao Dien", status: "active", brandId: BRANDS[1]!.brand_id }, "v2"],
    ]);
  });

  it("says a refused archive in its dialog, and archives at the new version", async () => {
    updateStore.mockRejectedValueOnce(stale()).mockResolvedValue(undefined);
    mountStores();
    await rowAct(STORE.name, "Archive");
    listStores.mockResolvedValue([{ ...STORE, etag: "v2" }]);
    press("Archive");
    await within(screen.getByRole("dialog")).findByRole("alert");
    press("Archive");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(updateStore.mock.calls.map((call) => call[3])).toEqual(["v1", "v2"]);
  });

  it("moves a group's member list too", async () => {
    setStoreGroupMembers.mockRejectedValueOnce(stale()).mockResolvedValue({ stores: [] });
    render(() => <StoreGroups />);
    await rowAct(GROUP.name, "Edit shops");
    listStoreGroups.mockResolvedValue([{ ...GROUP, store_ids: [STORE.store_id], etag: "g2" }]);
    press("Save");
    expect((await within(screen.getByRole("dialog")).findByRole("alert")).textContent).toContain(`(now “${STORE.name}”)`);
    press("Save");
    await waitFor(() => expect(setStoreGroupMembers).toHaveBeenCalledTimes(2));
    expect(setStoreGroupMembers.mock.calls[1]?.slice(2)).toEqual([[STORE.store_id], "g2"]);
  });
});
