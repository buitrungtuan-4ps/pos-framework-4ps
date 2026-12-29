// A form that refuses what was typed says so inside its own panel.
//
// Stations, Floor, Inventory, Campaigns and People drew the message at the top of the page, behind
// the open drawer's scrim, so pressing Save with a blank name looked like nothing had happened.
// Pinned on each screen: the refusal is in the dialog, is nowhere else, and is not there when the
// panel is opened again.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import type { Component } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import en from "../src/i18n/en.json";
import { Campaigns } from "../src/screens/Campaigns";
import { Floor } from "../src/screens/Floor";
import { Inventory } from "../src/screens/Inventory";
import { People } from "../src/screens/People";
import { Stations } from "../src/screens/Stations";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const words = en as Record<string, string>;
const { TENANT, STORE, AREA, PERSON, ROLE, updateRole, StaleError } = vi.hoisted(() => {
  const TENANT = "01M22190WCY5PS7KCA7ET7H679";
  const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
  const AREA = { area_id: "01AREAAAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT, store_id: STORE, name: "Hall", parent_area_id: null, status: "active", etag: "1" };
  const PERSON = { employee_id: "01EMPBBBBBBBBBBBBBBBBBBBBB", tenant_id: TENANT, code: "C02", name: "Test person", status: "active", has_pin: false, etag: "1" };
  const ROLE = { role_template_id: "01ROLEAAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT, name: "Cashier", permissions: [], permissions_with_approval: [], discount_ceiling_minor: null, discount_ceilings: [], status: "active", etag: "1" };
  class StaleError extends Error {
    isStale = true;
  }
  return { TENANT, STORE, AREA, PERSON, ROLE, updateRole: vi.fn(), StaleError };
});

vi.mock("../src/api/client", () => {
  const answers: Record<string, unknown> = {
    listAreas: [AREA],
    listRoles: [ROLE],
    listEmployeesPage: { items: [PERSON], total: 1, limit: 12, offset: 0 },
    configNodes: { current_version_id: null, nodes: [] },
    effectiveConfig: {},
  };
  const read = (name: string) => () => Promise.resolve(answers[name] ?? []);
  return {
    api: new Proxy({} as Record<string, unknown>, {
      get: (_, name: string) => (name === "updateRole" ? updateRole : read(name)),
    }),
    ApiError: StaleError,
    // The permission rollout and grant cards on People: nothing to say about any store.
    requestJson: () => Promise.resolve({ losses: [], stores: 0, ready: 0, not_checking: 0, not_checking_stores: [] }),
  };
});

/** Mounts `component` as the router would. */
function mount(component: Component) {
  const history = createMemoryHistory();
  history.set({ value: "/here" });
  render(() => (
    <MemoryRouter history={history}>
      <Route path="/here" component={component} />
    </MemoryRouter>
  ));
}

/** Presses the page's button once the screen has read what it needs to offer it. */
async function press(key: string, find: () => Promise<HTMLElement> = () => screen.findByRole("button", { name: words[key]! })) {
  const button = (await find()) as HTMLButtonElement;
  await waitFor(() => expect(button.disabled).toBe(false));
  fireEvent.click(button);
}

/** Presses `save` in the dialog and expects `refusal` in it, once in the whole page. */
async function refused(save: string, refusal: string) {
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: words[save]! }));
  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain(refusal);
  expect(screen.getAllByRole("alert")).toHaveLength(1);
}

describe("a form's refusal is drawn in its panel", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it.each([
    { name: "a station", component: Stations, open: "stations.addStation", refusal: "stations.nameRequired" },
    { name: "a table", component: Floor, open: "floor.addTable", refusal: "floor.labelRequired" },
    { name: "an ingredient", component: Inventory, open: "inventory.newIngredient", refusal: "inventory.nameRequired" },
    { name: "a campaign", component: Campaigns, open: "campaigns.new", refusal: "campaigns.nameRequired" },
    { name: "a role", component: People, open: "people.addRole", refusal: "people.roleNameRequired" },
  ])("$name without a name", async ({ component, open, refusal }) => {
    mount(component);
    await press(open);
    await refused("action.save", words[refusal]!);

    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: words["action.cancel"]! }));
    expect(screen.queryByRole("alert")).toBeNull();
    await press(open);
    await screen.findByRole("dialog");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("a PIN that is too short", async () => {
    mount(People);
    await press("people.setPin");
    await refused("people.setPin", "4");
  });

  it("a role somebody else changed, still said once the roles are read again", async () => {
    updateRole.mockRejectedValue(new StaleError("stale"));
    mount(People);
    const row = (await screen.findByText("Cashier", { selector: "td *, td" })).closest("tr")!;
    await press("people.edit", () => within(row).findByRole("button", { name: words["people.edit"]! }));
    await refused("action.save", words["people.stale"]!);
    await waitFor(() => expect(within(screen.getByRole("dialog")).getByRole("alert").textContent).toContain(words["people.stale"]!));
  });
});
