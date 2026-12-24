// People's role editor sets a ceiling per currency and saves it as the role API takes it (ADR-0303):
// each box read in its own currency's decimals, sorted by code, beside the single figure as it stood.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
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

describe("the role editor's ceilings", () => {
  it("adds a currency and saves each ceiling in its own minor units", async () => {
    const history = createMemoryHistory();
    history.set({ value: `/t/tenant/people?role=${CASHIER.role_template_id}` });
    render(() => (
      <MemoryRouter history={history}>
        <Route path="/t/:tenant/people" component={People} />
      </MemoryRouter>
    ));
    const vnd = await screen.findByLabelText("Discount ceiling (VND)");
    expect((vnd as HTMLInputElement).value).toBe("150,000");
    fireEvent.change(screen.getByRole("combobox", { name: messages["people.roleCeilingAdd"]! }), {
      target: { value: "INR" },
    });
    fireEvent.input(await screen.findByLabelText("Discount ceiling (INR)"), { target: { value: "25.50" } });
    const save = screen.getByRole("button", { name: messages["action.save"]! }) as HTMLButtonElement;
    // The screen is busy until its first load settles, and a busy screen's buttons are disabled.
    await waitFor(() => expect(save.disabled).toBe(false));
    fireEvent.click(save);
    await waitFor(() => expect(updateRole).toHaveBeenCalledTimes(1));
    expect(updateRole.mock.calls[0]![2]).toMatchObject({
      discount_ceiling_minor: 100000,
      discount_ceilings: [
        { currency_code: "INR", amount_minor: 2550 },
        { currency_code: "VND", amount_minor: 150000 },
      ],
    });
  });

  it("warns once before a save empties a box the role had while its single figure stands", async () => {
    const history = createMemoryHistory();
    history.set({ value: `/t/tenant/people?role=${CASHIER.role_template_id}` });
    render(() => (
      <MemoryRouter history={history}>
        <Route path="/t/:tenant/people" component={People} />
      </MemoryRouter>
    ));
    fireEvent.input(await screen.findByLabelText("Discount ceiling (VND)"), { target: { value: "" } });
    const save = screen.getByRole("button", { name: messages["action.save"]! }) as HTMLButtonElement;
    await waitFor(() => expect(save.disabled).toBe(false));
    fireEvent.click(save);
    expect(await screen.findByText(/Leaving the VND ceiling empty does not remove the ceiling there/)).toBeTruthy();
    expect(updateRole).not.toHaveBeenCalled();
    fireEvent.click(save);
    await waitFor(() => expect(updateRole).toHaveBeenCalledTimes(1));
    expect(updateRole.mock.calls[0]![2]).toMatchObject({ discount_ceiling_minor: 100000, discount_ceilings: [] });
  });
});
