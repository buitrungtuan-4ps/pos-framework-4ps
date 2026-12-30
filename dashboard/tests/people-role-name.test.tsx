// A role name the chain already uses is said in words under the name field, on a new role and on a
// rename, and goes away as soon as the name is changed.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { People } from "../src/screens/People";
import { selectTenant, setActingAdmin } from "../src/state/session";
import en from "../src/i18n/en.json";

const messages = en as Record<string, string>;
const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza" };
const LEAD = {
  role_template_id: "01ROLEAAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.id,
  name: "Lead",
  permissions: [],
  permissions_with_approval: [],
  discount_ceiling_minor: null,
  discount_ceilings: [],
  status: "active",
  etag: "r1",
};

const { refuse, ApiError } = vi.hoisted(() => {
  class ApiError extends Error {
    readonly status = 409;
    readonly canonical = "ALREADY_EXISTS";
    readonly details = [{ field: "name", reason: "ALREADY_EXISTS" }];
  }
  return { ApiError, refuse: () => Promise.reject(new ApiError("another role already has that name")) };
});

vi.mock("../src/api/client", () => ({
  api: {
    listRoles: () => Promise.resolve([LEAD]),
    permissionCatalogue: () => Promise.resolve([]),
    listStoreGroups: () => Promise.resolve([]),
    listEmployeesPage: () => Promise.resolve({ items: [], total: 0, limit: 12, offset: 0 }),
    listAssignmentsByStore: () => Promise.resolve([]),
    createRole: refuse,
    updateRole: refuse,
  },
  ApiError,
}));

beforeEach(() => {
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
  selectTenant(TENANT.id, TENANT.name);
});
afterEach(() => {
  cleanup();
  setActingAdmin(null);
});

/** Opens the editor by `button`, names the role "Cashier" and saves. */
async function saveAsCashier(button: string) {
  const history = createMemoryHistory();
  history.set({ value: "/t/tenant/people" });
  render(() => (
    <MemoryRouter history={history}>
      <Route path="/t/:tenant/people" component={People} />
    </MemoryRouter>
  ));
  await screen.findByText(LEAD.name);
  const opener = screen.getByRole("button", { name: button }) as HTMLButtonElement;
  await waitFor(() => expect(opener.disabled).toBe(false));
  fireEvent.click(opener);
  const field = await screen.findByPlaceholderText(messages["people.roleNamePlaceholder"]!);
  fireEvent.input(field, { target: { value: "Cashier" } });
  fireEvent.click(screen.getByRole("button", { name: messages["action.save"]! }));
  return field;
}

describe("a role name in use", () => {
  it.each(["people.addRole", "people.edit"])("is said under the name field (%s)", async (button) => {
    const field = await saveAsCashier(messages[button]!);
    const words = await screen.findByText(messages["people.roleNameTaken"]!);
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(field.getAttribute("aria-describedby")).toBe(words.id);
    fireEvent.input(field, { target: { value: "Cashier 2" } });
    expect(screen.queryByText(messages["people.roleNameTaken"]!)).toBeNull();
    expect(field.getAttribute("aria-invalid")).toBeNull();
  });
});
