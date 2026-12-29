// What is kept of a person who has left, on People (ADR-0362): the period, which is off until an owner
// sets it and whose reach is counted before it can be saved, and erasing one archived person at once.
// Fake people only.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Employee } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import { EmployeeStatusButtons } from "../src/screens/people/EmployeeStatusButtons";
import { KeptNames } from "../src/screens/people/KeptNames";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const calls = vi.hoisted(() => ({ values: vi.fn(), put: vi.fn(), erase: vi.fn(), count: vi.fn() }));

vi.mock("../src/api/leavers", () => ({ countLeavers: calls.count }));
vi.mock("../src/api/client", () => ({
  api: { listSettingValues: calls.values, putSetting: calls.put, eraseSubject: calls.erase },
  ApiError: class ApiError extends Error {},
}));

const period = (value: number) => [
  { setting_key: "people.archived_kept_days", scope: "SETTING_SCOPE_TENANT", scope_id: TENANT, value },
];
const person = (over: Partial<Employee>): Employee => ({
  employee_id: "01EMPAAAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT,
  code: "C77",
  name: "Fake Leaver",
  status: "archived",
  has_pin: false,
  masked: false,
  etag: "1",
  ...over,
});
const button = (name: string) => screen.queryByRole("button", { name }) as HTMLButtonElement | null;

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  calls.values.mockResolvedValue([]);
  calls.put.mockResolvedValue({ stores: [] });
  calls.erase.mockResolvedValue({ erased: true, already_masked: false });
});
afterEach(cleanup);

describe("how long a leaver's name is kept", () => {
  const type = async (days: string) => {
    const field = await screen.findByLabelText(/Days a name is kept/);
    fireEvent.input(field, { target: { value: days } });
  };

  it("says it is off, counts whom a period would affect, and saves only after both", async () => {
    let answer: (read: { would_mask: number }) => void = () => {};
    calls.count.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    render(() => <KeptNames tenant={TENANT} />);
    expect(await screen.findByText(/^Off:/)).toBeTruthy();
    expect(button("Save")).toBeNull();

    await type("400");
    expect(button("Save")!.disabled).toBe(true);
    await waitFor(() => expect(calls.count).toHaveBeenCalledWith(TENANT, 400));
    expect(button("Save")!.disabled).toBe(true);
    answer({ would_mask: 3 });
    expect(await screen.findByText(/^3 people's names and codes/)).toBeTruthy();

    fireEvent.click(button("Save")!);
    const asked = await screen.findByRole("dialog");
    expect(asked.textContent).toContain("3 people would lose");
    expect(calls.put).not.toHaveBeenCalled();
    fireEvent.click(within(asked).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(calls.put).toHaveBeenCalledWith(TENANT, "people.archived_kept_days", "SETTING_SCOPE_TENANT", TENANT, 400),
    );
    expect(await screen.findByText(/kept for 400 days/)).toBeTruthy();
  });

  it("does not save a period it could not count, and turns off without counting", async () => {
    calls.values.mockResolvedValue(period(400));
    calls.count.mockRejectedValue(new Error("unreachable"));
    render(() => <KeptNames tenant={TENANT} />);
    expect(await screen.findByText(/kept for 400 days/)).toBeTruthy();
    await type("30");
    await waitFor(() => expect(calls.count).toHaveBeenCalledWith(TENANT, 30));
    expect(button("Save")!.disabled).toBe(true);

    await type("0");
    await waitFor(() => expect(button("Save")!.disabled).toBe(false));
    fireEvent.click(button("Save")!);
    await waitFor(() => expect(calls.put.mock.calls[0]?.[4]).toBe(0));
    expect(calls.count).toHaveBeenCalledTimes(1);
  });
});

describe("erasing one person", () => {
  const erased = vi.fn();
  const row = (employee: Employee, canErase = true) =>
    render(() => (
      <EmployeeStatusButtons tenant={TENANT} employee={employee} busy={false} canErase={canErase} setStatus={async () => {}} erased={erased} />
    ));

  it("asks for the staff code first, then erases them by their id", async () => {
    row(person({}));
    fireEvent.click(button("Erase")!);
    const asked = await screen.findByRole("dialog");
    const confirm = within(asked).getByRole("button", { name: "Erase" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    fireEvent.input(within(asked).getByRole("textbox"), { target: { value: "C77" } });
    expect(confirm.disabled).toBe(false);
    fireEvent.click(confirm);
    await waitFor(() => expect(calls.erase).toHaveBeenCalledWith(TENANT, "01EMPAAAAAAAAAAAAAAAAAAAAA"));
    await waitFor(() => expect(erased).toHaveBeenCalledTimes(1));
  });

  it("is offered only for somebody archived, only to an owner, and only once", () => {
    row(person({ status: "active" }));
    expect(button("Erase")).toBeNull();
    cleanup();
    row(person({}), false);
    expect(button("Erase")).toBeNull();
    expect(button("Restore")).not.toBeNull();
    cleanup();
    row(person({ masked: true }));
    expect(screen.queryAllByRole("button")).toHaveLength(0);
  });
});
