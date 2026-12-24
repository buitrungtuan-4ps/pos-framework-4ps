// Moving a store to checking each person's permissions, and pausing it (ADR-0272).
//
// `permissions.enforced` is not a setting any more. Pinned here:
//   * a store that is not ready says what keeps it — people without a role, everyday acts nobody
//     there may do, acts nobody there may approve — and cannot be moved;
//   * a ready store is moved only after a confirmation, through the enforce route;
//   * a store that checks can be paused, after its own confirmation, through the pause route;
//   * only an owner or an admin is offered either.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { PermissionsReadiness } from "../src/api/schemas";
import { PermissionsSwitch } from "../src/components/PermissionsSwitch";
import { setLocale } from "../src/i18n";
import { setActingAdmin } from "../src/state/session";

const enforcePermissions = vi.fn();
const pausePermissions = vi.fn();

vi.mock("../src/api/permissions-switch", () => ({
  enforcePermissions: (...args: unknown[]) => enforcePermissions(...args),
  pausePermissions: (...args: unknown[]) => pausePermissions(...args),
}));

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const READY: PermissionsReadiness = {
  store_id: STORE,
  enforced: false,
  roles: [{ role_template_id: "01ROLEAAAAAAAAAAAAAAAAAAAA", name: "Manager", people: 1, missing: [] }],
  people_without_role: 0,
  uncovered: [],
  without_approver: [],
  ready: true,
};

function signInAs(role: "owner" | "ops") {
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role, status: "active" });
}

function mount(readiness: PermissionsReadiness, onChanged = vi.fn()) {
  render(() => (
    <PermissionsSwitch tenant={TENANT} store={STORE} readiness={readiness} onChanged={onChanged} />
  ));
  return onChanged;
}

describe("checking each person's permissions", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setLocale("en");
    signInAs("owner");
    enforcePermissions.mockResolvedValue({ stores: [] });
    pausePermissions.mockResolvedValue({ stores: [] });
  });
  afterEach(cleanup);

  it("says what keeps a store from being ready, and does not let it move", () => {
    mount({
      ...READY,
      ready: false,
      people_without_role: 2,
      uncovered: [{ id: "sales.line.add", group: "SALES", risk: "LOW" }],
      without_approver: [{ id: "billing.bill.void", group: "BILLING", risk: "HIGH" }],
    });
    expect(screen.getByText(/does not check each person's permissions yet/)).toBeTruthy();
    expect(screen.getByText(/2 people at this store hold no role/)).toBeTruthy();
    expect(screen.getByText(/^No role at this store can do: /)).toBeTruthy();
    expect(screen.getByText(/^Nobody at this store can approve: /)).toBeTruthy();
    const move = screen.getByRole("button", { name: "Check each person's permissions" }) as HTMLButtonElement;
    expect(move.disabled).toBe(true);
  });

  it("moves a ready store only after the confirmation", async () => {
    const changed = mount(READY);
    fireEvent.click(screen.getByRole("button", { name: "Check each person's permissions" }));
    expect(enforcePermissions).not.toHaveBeenCalled();
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(dialog.querySelectorAll("button")[dialog.querySelectorAll("button").length - 1]!);
    await waitFor(() => expect(enforcePermissions).toHaveBeenCalledWith(TENANT, STORE));
    await waitFor(() => expect(changed).toHaveBeenCalled());
  });

  it("pauses a store that checks, after its own confirmation", async () => {
    mount({ ...READY, enforced: true });
    expect(screen.getByText(/This store checks each person's permissions/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Pause permission checks" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(dialog.querySelectorAll("button")[dialog.querySelectorAll("button").length - 1]!);
    await waitFor(() => expect(pausePermissions).toHaveBeenCalledWith(TENANT, STORE));
  });

  it("offers neither to a console role that does not manage people", () => {
    signInAs("ops");
    mount(READY);
    expect(screen.queryByRole("button", { name: "Check each person's permissions" })).toBeNull();
  });
});
