// The forms of the back-of-house screens, overtaken by somebody else's save (ADR-0094). The rules
// are `edit-after-stale.test.tsx`'s; pinned here is that each screen has them: the form stays open
// with what was typed, says what the other person saved, and saves at the version the row has now.
// Closing one with something typed asks first.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import en from "../src/i18n/en.json";
import { Campaigns } from "../src/screens/Campaigns";
import { Floor } from "../src/screens/Floor";
import { Inventory } from "../src/screens/Inventory";
import { Stations } from "../src/screens/Stations";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const words = en as Record<string, string>;
const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const base = { tenant_id: TENANT, store_id: STORE, status: "active", etag: "1" };

const AREA = { ...base, area_id: "01AREAAAAAAAAAAAAAAAAAAAAA", name: "Hall", parent_area_id: null };
const TABLE = { ...base, table_id: "01TABLEAAAAAAAAAAAAAAAAAAA", area_id: AREA.area_id, label: "Before", seats: 4, position: null };
const STATION = { ...base, station_id: "01STATIONAAAAAAAAAAAAAAAAA", name: "Before", backup_station_id: null, is_default: false, late_after_seconds: null, ticket_language: null };
const SUPPLIER = { ...base, id: "01SUPPLIERAAAAAAAAAAAAAAAA", name: "Before" };
const CAMPAIGN = { ...base, id: "01CAMPAIGNAAAAAAAAAAAAAAAA", name: "Before", kind: "bill_level", priority: 0, action: { type: "percentage", rate: { numerator: 1000, denominator: 10_000 } } };
const FLOUR = { ...base, id: "01FLOURAAAAAAAAAAAAAAAAAAA", name: "Flour", unit: "UNIT_OF_MEASURE_GRAM" };

const answer = () => vi.fn<(...args: unknown[]) => Promise<unknown>>();
const answers: Record<string, ReturnType<typeof answer>> = {};

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: (_, name: string) => (...args: unknown[]) => answers[name]?.(...args) ?? Promise.resolve([]) }),
}));

const { ApiError } = await import("../src/api/client");

const dialog = () => within(screen.getByRole("dialog"));
const press = (key: string) => fireEvent.click(dialog().getByRole("button", { name: words[key]! }));

/** Opens the editor of the row named `name`, behind its menu where it has one. */
async function edit(name: string) {
  const row = (await screen.findByText(name, { selector: "td, td *" })).closest("tr")!;
  const menu = within(row).queryByRole("button", { name: words["common.actions"]! });
  if (menu) {
    fireEvent.click(menu);
  }
  fireEvent.click(await within(row).findByRole("button", { name: /^Edit/ }));
  await screen.findByRole("dialog");
}

const SCREENS = [
  { name: "a station", component: Stations, list: "listStations", row: STATION, theirs: { name: "Theirs" }, update: "updateStation", label: "stations.name", view: null },
  { name: "a table", component: Floor, list: "listTables", row: TABLE, theirs: { label: "Theirs" }, update: "updateTable", label: "floor.label", view: "floor.listView" },
  { name: "a supplier", component: Inventory, list: "listSuppliers", row: SUPPLIER, theirs: { name: "Theirs" }, update: "updateSupplier", label: "inventory.name", view: null },
  { name: "a campaign", component: Campaigns, list: "listCampaigns", row: CAMPAIGN, theirs: { name: "Theirs" }, update: "updateCampaign", label: "campaigns.name", view: null },
] as const;

describe("a back-of-house form overtaken by somebody else's save", () => {
  beforeEach(() => {
    localStorage.clear();
    for (const name of Object.keys(answers)) {
      delete answers[name];
    }
    answers["configNodes"] = answer().mockResolvedValue({ current_version_id: null, nodes: [] });
    answers["listAreas"] = answer().mockResolvedValue([AREA]);
    answers["listIngredients"] = answer().mockResolvedValue([FLOUR]);
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it.each(SCREENS)("$name is saved at the version it has now", async ({ component, list, row, theirs, update, label, view }) => {
    answers[list] = answer().mockResolvedValue([row]);
    answers[update] = answer()
      .mockRejectedValueOnce(new ApiError(412, "version mismatch", "FAILED_PRECONDITION"))
      .mockResolvedValue(undefined);
    render(() => (
      <MemoryRouter>
        <Route path="/" component={component} />
      </MemoryRouter>
    ));
    if (view !== null) {
      fireEvent.click(await screen.findByRole("tab", { name: words[view]! }));
    }
    await edit("Before");
    const field = dialog().getByLabelText(new RegExp(`^${words[label]!}`)) as HTMLInputElement;
    fireEvent.input(field, { target: { value: "Mine" } });

    answers[list]!.mockResolvedValue([{ ...row, ...theirs, etag: "2" }]);
    press("action.save");
    expect((await dialog().findByRole("alert")).textContent).toContain("(now “Theirs”)");
    expect(field.value).toBe("Mine");

    // Something is typed, so leaving asks.
    press("action.cancel");
    expect(dialog().getByText(words["form.discardPrompt"]!)).toBeTruthy();
    press("form.keepEditing");

    press("action.save");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(answers[update]!.mock.calls.map((call) => call.find((arg) => arg === "1" || arg === "2"))).toEqual(["1", "2"]);
    expect(JSON.stringify(answers[update]!.mock.calls[1])).toContain("Mine");
  });
});
