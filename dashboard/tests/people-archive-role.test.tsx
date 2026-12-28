// Archiving a role reaches every store where someone holds it as soon as it is saved, and restoring it
// publishes nothing (ADR-0158 decision 7), so the button asks before it acts.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { People } from "../src/screens/People";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";
import en from "../src/i18n/en.json";

const messages = en as Record<string, string>;
const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza" };
const STORE = { id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Store 1" };

const CASHIER = {
  role_template_id: "01ROLEAAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.id,
  name: "Cashier",
  permissions: [],
  permissions_with_approval: [],
  discount_ceiling_minor: 100000,
  discount_ceilings: [{ currency_code: "VND", amount_minor: 150000 }],
  status: "active",
  etag: "r1",
};

const updateRole = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listRoles: () => Promise.resolve([CASHIER]),
    permissionCatalogue: () => Promise.resolve([]),
    listStoreGroups: () => Promise.resolve([]),
    listEmployeesPage: () => Promise.resolve({ items: [], total: 0, limit: 12, offset: 0 }),
    listAssignmentsByStore: () => Promise.resolve([]),
    updateRole: (...args: unknown[]) => updateRole(...args),
  },
  ApiError: class ApiError extends Error {},
}));

beforeEach(() => {
  setActingAdmin({
    id: "01ADMINAAAAAAAAAAAAAAAAAAA",
    email: "admin@example.test",
    name: "Admin",
    role: "owner",
    status: "active",
  });
  selectTenant(TENANT.id, TENANT.name);
  selectStore(STORE.id, STORE.name);
  updateRole.mockReset();
  updateRole.mockResolvedValue(null);
});

afterEach(() => {
  cleanup();
  setActingAdmin(null);
});

describe("archiving a role", () => {
  it("asks first, and sends nothing until it is confirmed", async () => {
    const history = createMemoryHistory();
    history.set({ value: "/t/tenant/people" });
    render(() => (
      <MemoryRouter history={history}>
        <Route path="/t/:tenant/people" component={People} />
      </MemoryRouter>
    ));
    const archive = async () => {
      const button = (await screen.findAllByRole("button", { name: messages["people.archive"]! }))[0] as HTMLButtonElement;
      await waitFor(() => expect(button.disabled).toBe(false));
      fireEvent.click(button);
      return screen.findByRole("dialog");
    };

    const asked = await archive();
    expect(asked.textContent).toContain("Cashier");
    expect(updateRole).not.toHaveBeenCalled();
    fireEvent.click(within(asked).getByRole("button", { name: messages["action.cancel"]! }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(updateRole).not.toHaveBeenCalled();

    fireEvent.click(within(await archive()).getByRole("button", { name: messages["people.archive"]! }));
    await waitFor(() => expect(updateRole).toHaveBeenCalledTimes(1));
    expect(updateRole.mock.calls[0]?.[2]).toMatchObject({ name: "Cashier", status: "archived" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});
