// Copying a channel's sale-screen buttons is a request per button. One refusal used to end the copy
// with the page unaware of the buttons already made, so trying again was refused for each of them.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { MemoryRouter, Route } from "@solidjs/router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { t } from "../src/i18n";
import { Layout } from "../src/screens/Layout";
import { selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const CATEGORY = { display_category_id: "cat", tenant_id: TENANT, name: "Pizza", parent_category_id: null, sort: 0, status: "active", etag: "1" };
type Button = { menu_item_id: string; sales_channel: string; label: string; sort: number; etag: string };
const button = (menu_item_id: string, sales_channel: string, sort: number): Button => ({ menu_item_id, sales_channel, label: `Dish ${menu_item_id}`, sort, etag: "1" });

/** The buttons the cloud holds. It makes no button twice. */
let held: Button[] = [];

const answer = () => vi.fn<(...args: unknown[]) => Promise<unknown>>();
const answers: Record<string, ReturnType<typeof answer>> = {};

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: (_, name: string) => (...args: unknown[]) => answers[name]?.(...args) ?? Promise.resolve([]) }),
}));

const { ApiError } = await import("../src/api/client");

describe("copying a channel's buttons", () => {
  beforeEach(() => {
    localStorage.clear();
    held = ["a", "b", "c"].map((id, index) => button(id, "SALES_CHANNEL_DINE_IN", index));
    answers["listLayoutButtons"] = answer().mockImplementation(() =>
      Promise.resolve(held.map((row) => ({ ...row, tenant_id: TENANT, display_category_id: "cat", display_subcategory_id: null, position: null }))),
    );
    answers["listDisplayCategories"] = answer().mockResolvedValue([CATEGORY]);
    let refusals = 1;
    answers["createLayoutButton"] = answer().mockImplementation((...args) => {
      const [, channel, item, fields] = args as [string, string, string, { sort: number }];
      if (held.some((row) => row.sales_channel === channel && row.menu_item_id === item)) {
        return Promise.reject(new ApiError(409, "exists", "ALREADY_EXISTS"));
      }
      if (item === "b" && refusals-- > 0) {
        return Promise.reject(new ApiError(503, "unavailable", "UNAVAILABLE"));
      }
      held = [...held, button(item, channel, fields.sort)];
      return Promise.resolve(undefined);
    });
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
    selectTenant(TENANT, "Demo Pizza Vietnam");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("goes on past a refusal, names it, and finishes when tried again", async () => {
    render(() => (
      <MemoryRouter>
        <Route path="/" component={() => <Layout />} />
      </MemoryRouter>
    ));
    const target = await screen.findByLabelText(new RegExp(`^${t("layout.copyTarget")}`));
    fireEvent.change(target, { target: { value: "SALES_CHANNEL_TAKEAWAY" } });
    fireEvent.click(screen.getByRole("button", { name: t("layout.copyAction") }));
    const dialog = within(await screen.findByRole("dialog"));
    fireEvent.click(dialog.getByRole("button", { name: t("layout.copyAction") }));

    const said = (await dialog.findByRole("alert")).textContent;
    expect(said).toContain(t("layout.copyPartial", { copied: 2, refused: 1 }));
    expect(said).toContain("Dish b");
    expect(held.filter((row) => row.sales_channel === "SALES_CHANNEL_TAKEAWAY").map((row) => row.menu_item_id)).toEqual(["a", "c"]);

    fireEvent.click(dialog.getByRole("button", { name: t("layout.copyAction") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(answers["createLayoutButton"]!.mock.calls.map((call) => call[2])).toEqual(["a", "b", "c", "b"]);
  });
});
