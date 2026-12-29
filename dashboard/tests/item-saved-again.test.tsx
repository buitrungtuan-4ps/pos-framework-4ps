// The item drawer writes the item and then its price. A refused price left the drawer on the item's
// version from before the first write, so Save again was refused as somebody else's change. Pinned:
//
//   * the retry goes from the item as it was just saved, with the price still typed;
//   * a price somebody else changed keeps what was typed here and names theirs.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CatalogItems } from "../src/screens/catalog/Items";
import { SALES_CHANNELS } from "../src/lib/channels";
import { selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const ITEM = {
  menu_item_id: "01M2219ITEM000000000000000",
  tenant_id: TENANT,
  name: "Margherita (demo)",
  name_translations: {},
  tax_class_id: "01M2219TAX0000000000000000",
  item_category_id: null,
  item_subcategory_id: null,
  image_ref: null,
  status: "active",
  etag: "1",
};
const placement = (amount: number, etag: string) => ({
  menu_id: "menu-1",
  menu_item_id: ITEM.menu_item_id,
  menu_section_id: null,
  available: true,
  prices: SALES_CHANNELS.map((channel) => ({ sales_channel: channel, unit_price: { currency_code: "VND", amount_minor: amount } })),
  etag,
});

const answer = () => vi.fn<(...args: unknown[]) => Promise<unknown>>();
const answers: Record<string, ReturnType<typeof answer>> = {};

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: (_, name: string) => (...args: unknown[]) => answers[name]?.(...args) ?? Promise.resolve([]) }),
}));

const { ApiError } = await import("../src/api/client");
const dialog = () => within(screen.getByRole("dialog"));
const save = () => fireEvent.click(dialog().getByRole("button", { name: "Save" }));

/** Opens the item's drawer and types a price of 200,000. */
async function typePrice() {
  render(() => (
    <MemoryRouter>
      <Route path="/" component={CatalogItems} />
    </MemoryRouter>
  ));
  const row = (await screen.findByText(ITEM.name, { selector: "td, td *" })).closest("tr")!;
  const menu = within(row).queryByRole("button", { name: "Actions" });
  if (menu) {
    fireEvent.click(menu);
  }
  fireEvent.click(within(row).getByRole("button", { name: "Edit" }));
  const field = (await waitFor(() => dialog().getByLabelText(/^Default price/))) as HTMLInputElement;
  await waitFor(() => expect(field.value).toBe("189,000"));
  fireEvent.input(field, { target: { value: "200000" } });
  fireEvent.blur(field);
  return field;
}

describe("an item and its price", () => {
  beforeEach(() => {
    localStorage.clear();
    let version = 1;
    answers["listItemsPage"] = answer().mockImplementation(() => Promise.resolve({ items: [{ ...ITEM, etag: String(version) }], total: 1, limit: 12, offset: 0 }));
    answers["updateItem"] = answer().mockImplementation((...args) =>
      args[3] === String(version) ? Promise.resolve({ ...ITEM, etag: String(++version) }) : Promise.reject(new ApiError(412, "version mismatch", "FAILED_PRECONDITION")),
    );
    answers["listTaxRates"] = answer().mockResolvedValue({ value: [], etag: null });
    answers["listMenus"] = answer().mockResolvedValue([{ menu_id: "menu-1", name: "Main (demo)", status: "active", parent_menu_id: null }]);
    answers["listPlacements"] = answer().mockResolvedValue([placement(189_000, "p1")]);
    answers["updatePlacement"] = answer();
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
    selectTenant(TENANT, "Demo Pizza Vietnam");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("are saved by pressing Save again after the price was refused", async () => {
    answers["updatePlacement"]!.mockRejectedValueOnce(new ApiError(503, "unavailable", "UNAVAILABLE")).mockResolvedValue(undefined);
    const field = await typePrice();
    save();
    await dialog().findByRole("alert");
    expect(field.value).toBe("200,000");
    save();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(answers["updateItem"]!.mock.calls.map((call) => call[3])).toEqual(["1", "2"]);
    expect(answers["updatePlacement"]).toHaveBeenCalledTimes(2);
  });

  it("keep a typed price somebody else also changed, and say theirs", async () => {
    answers["updatePlacement"]!.mockRejectedValueOnce(new ApiError(412, "version mismatch", "FAILED_PRECONDITION")).mockResolvedValue(undefined);
    const field = await typePrice();
    answers["listPlacements"]!.mockResolvedValue([placement(195_000, "p2")]);
    save();
    expect((await dialog().findByRole("alert")).textContent).toContain("195,000");
    expect(field.value).toBe("200,000");
    save();
    await waitFor(() => expect(answers["updatePlacement"]).toHaveBeenCalledTimes(2));
    expect(answers["updatePlacement"]!.mock.calls.map((call) => call[3])).toEqual(["p1", "p2"]);
  });
});
