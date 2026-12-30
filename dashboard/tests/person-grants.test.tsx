// "Roles at a scope" on a person in People (ADR-0294 decision 2, ADR-0296): the grants are listed by
// name, a new one sends exactly the scope chosen, a revoke asks first, a refusal is shown in its
// words ("You need: …" for a missing permission), and without console.people.manage nothing is
// offered. Fake people and places only.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "../src/api/client";
import { PersonGrants } from "../src/components/PersonGrants";
import { setLocale } from "../src/i18n";
import { pickPlace } from "./pick-place";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = { store_id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Fake Thảo Điền", status: "active" };
const GROUP = { group_id: "01GROUPAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT, name: "Fake airport stores", status: "active", store_ids: [], etag: "g1" };
const MANAGER = { role_template_id: "01ROLEAAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT, name: "Store manager", permissions: [], permissions_with_approval: [], discount_ceiling_minor: null, discount_ceilings: [], status: "active", etag: "r1" };
const PERSON = { employee_id: "01EMPAAAAAAAAAAAAAAAAAAAAA", tenant_id: TENANT, code: "F01", name: "Fake Person", status: "active", has_pin: true, etag: "e1" };
const grant = (grant_id: string, scope_kind: string, scope_id?: string) => ({
  grant_id, scope_kind, scope_id, tenant_id: TENANT, employee_id: PERSON.employee_id, role_template_id: MANAGER.role_template_id, created_by: "01ADMINAAAAAAAAAAAAAAAAAAA",
});

const listGrants = vi.fn();
const createGrant = vi.fn();
const revokeGrant = vi.fn();
vi.mock("../src/api/grants", () => ({
  listGrants: (...args: unknown[]) => listGrants(...args),
  createGrant: (...args: unknown[]) => createGrant(...args),
  revokeGrant: (...args: unknown[]) => revokeGrant(...args),
}));
vi.mock("../src/api/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/api/client")>()),
  api: {
    listStores: () => Promise.resolve([STORE]),
    listCountries: () => Promise.resolve([{ code: "VN", display_name: "Vietnam" }]),
  },
}));

const onPublished = vi.fn();
async function open(canManage = true) {
  render(() => (
    <PersonGrants tenant={TENANT} tenantLabel="Fake Pizza Chain" employee={PERSON as never} roles={[MANAGER] as never} groups={[GROUP] as never} canManage={canManage} onPublished={onPublished} />
  ));
  fireEvent.click(screen.getByRole("button", { name: "Roles at a scope" }));
  await waitFor(() => expect(listGrants).toHaveBeenCalledWith(TENANT, PERSON.employee_id));
}
const choose = (label: string, value: string) =>
  fireEvent.change(screen.getByRole("combobox", { name: label }), { target: { value } });

describe("roles at a scope", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setLocale("en");
    listGrants.mockResolvedValue([
      grant("01GRANTAAAAAAAAAAAAAAAAAAA", "GRANT_SCOPE_STORE", STORE.store_id),
      grant("01GRANTBBBBBBBBBBBBBBBBBBB", "GRANT_SCOPE_COUNTRY", "VN"),
      grant("01GRANTCCCCCCCCCCCCCCCCCCC", "GRANT_SCOPE_STORE_GROUP", GROUP.group_id),
      grant("01GRANTDDDDDDDDDDDDDDDDDDD", "GRANT_SCOPE_TENANT"),
    ]);
  });
  afterEach(() => cleanup());

  it("lists each grant with its role, its scope kind and the place by name", async () => {
    await open();
    expect(await screen.findByText("Fake airport stores")).toBeTruthy();
    expect(screen.getByRole("cell", { name: "Fake Thảo Điền" })).toBeTruthy();
    expect(screen.getByText("Vietnam (VN)")).toBeTruthy();
    expect(screen.getByText("Fake Pizza Chain")).toBeTruthy();
    expect(screen.getAllByRole("cell", { name: "Store manager" })).toHaveLength(4);
    expect(screen.getByRole("cell", { name: "A country" })).toBeTruthy();
  });

  it("adds a role at a store group, sending that group's id, and reads the grants again", async () => {
    createGrant.mockResolvedValue({ grant_id: "01GRANTEEEEEEEEEEEEEEEEEEE", stores: [] });
    await open();
    await screen.findByText("Fake airport stores");
    choose("Role", MANAGER.role_template_id);
    choose("Applies to", "GRANT_SCOPE_STORE_GROUP");
    pickPlace("Where", "Fake airport stores");
    fireEvent.click(screen.getByRole("button", { name: "Add a role" }));
    await waitFor(() =>
      expect(createGrant).toHaveBeenCalledWith(TENANT, PERSON.employee_id, {
        role_template_id: MANAGER.role_template_id,
        scope_kind: "GRANT_SCOPE_STORE_GROUP",
        scope_id: GROUP.group_id,
      }),
    );
    expect(onPublished).toHaveBeenCalledWith({ grant_id: "01GRANTEEEEEEEEEEEEEEEEEEE", stores: [] });
    await waitFor(() => expect(listGrants).toHaveBeenCalledTimes(2));
  });

  it("sends no place for the whole chain, and asks for one otherwise", async () => {
    createGrant.mockResolvedValue({ grant_id: "01GRANTEEEEEEEEEEEEEEEEEEE", stores: [] });
    await open();
    await screen.findByText("Fake airport stores");
    choose("Role", MANAGER.role_template_id);
    fireEvent.click(screen.getByRole("button", { name: "Add a role" }));
    expect(await screen.findByText("Choose a role and where it applies.")).toBeTruthy();
    expect(createGrant).not.toHaveBeenCalled();
    choose("Applies to", "GRANT_SCOPE_TENANT");
    fireEvent.click(screen.getByRole("button", { name: "Add a role" }));
    await waitFor(() =>
      expect(createGrant).toHaveBeenCalledWith(TENANT, PERSON.employee_id, {
        role_template_id: MANAGER.role_template_id,
        scope_kind: "GRANT_SCOPE_TENANT",
      }),
    );
  });

  it("revokes only after a confirmation that names the role and the place", async () => {
    revokeGrant.mockResolvedValue({ stores: [] });
    await open();
    await screen.findByText("Fake airport stores");
    fireEvent.click(screen.getAllByRole("button", { name: "Revoke" })[0]!);
    expect(revokeGrant).not.toHaveBeenCalled();
    expect(screen.getByText(/Store manager at Fake Thảo Điền will be revoked/)).toBeTruthy();
    expect(screen.getByText("Revoke this role?")).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: "Revoke" }).at(-1)!);
    await waitFor(() => expect(revokeGrant).toHaveBeenCalledWith(TENANT, "01GRANTAAAAAAAAAAAAAAAAAAA"));
  });

  it("shows a refusal for a missing permission as “You need: …”", async () => {
    createGrant.mockRejectedValue(
      new ApiError(403, "insufficient permissions", "PERMISSION_DENIED", [], false, "console.people.manage"),
    );
    await open();
    await screen.findByText("Fake airport stores");
    choose("Role", MANAGER.role_template_id);
    pickPlace("Where", "Fake Thảo Điền");
    fireEvent.click(screen.getByRole("button", { name: "Add a role" }));
    expect(
      await screen.findByText("You need: Manage people, roles and grants. Ask someone who holds it."),
    ).toBeTruthy();
  });

  it("offers no add and no revoke without console.people.manage", async () => {
    await open(false);
    await screen.findByText("Fake airport stores");
    expect(screen.queryByRole("button", { name: "Revoke" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add a role" })).toBeNull();
    expect(screen.getByText("Only someone who can manage people can add or revoke a role.")).toBeTruthy();
  });
});
