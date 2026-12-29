// Lowering how long a store keeps its events (ADR-0374 decision 3): the cloud counts the stores that would
// keep less, the console says so in words, and Save waits for the count and for the notice. Fake ids only.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { SettingDefinition } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import { revertSetting } from "../src/lib/settings-edit";
import { SettingEditor } from "../src/screens/settings-area/SettingEditor";
import { selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const requestJson = vi.hoisted(() => vi.fn());

vi.mock("../src/api/client", () => ({
  api: {},
  requestJson,
  ApiError: class ApiError extends Error {},
}));

const RETENTION: SettingDefinition = {
  setting_key: "retention.event_log_days",
  node: "retention",
  field: "event_log_days",
  kind: "SETTING_KIND_INT",
  default: 90,
  min: 30,
  max: 3650,
  scopes: ["SETTING_SCOPE_TENANT", "SETTING_SCOPE_STORE"],
  since: "0.0.0",
  confirm: { lowered: true, notice: "settings.item.retention.event_log_days.confirm" },
};

const save = vi.fn();
const type = (days: string) => fireEvent.input(screen.getByRole("spinbutton"), { target: { value: days } });
const saveButton = () => screen.queryByRole("button", { name: "Save" }) as HTMLButtonElement | null;
const notice = () => screen.queryByRole("checkbox") as HTMLInputElement | null;

describe("lowering a number that deletes for good", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    setLocale("en");
    selectTenant(TENANT, "Demo Pizza");
    save.mockResolvedValue(true);
    render(() => (
      <SettingEditor setting={RETENTION} start={120} target="every store" place={`SETTING_SCOPE_TENANT:${TENANT}`} busy={false} save={save} />
    ));
  });
  afterEach(cleanup);

  it("says how many stores would delete, and saves only once that is confirmed", async () => {
    let answer: (read: { stores: number }) => void = () => {};
    requestJson.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    type("60");
    await waitFor(() => expect(requestJson).toHaveBeenCalledTimes(1));
    expect(saveButton()!.disabled).toBe(true);
    const asked = String(requestJson.mock.calls[0]?.[1]);
    for (const part of ["/admin/settings/lowering?", `scope_id=${TENANT}`, "scope=SETTING_SCOPE_TENANT", "value=60"]) {
      expect(asked).toContain(part);
    }
    answer({ stores: 3 });
    expect(await screen.findByText(/^3 stores would keep less/)).toBeTruthy();
    expect(saveButton()!.disabled).toBe(true);
    fireEvent.click(notice()!);
    expect(saveButton()!.disabled).toBe(false);
    fireEvent.click(saveButton()!);
    await waitFor(() => expect(save).toHaveBeenCalledWith(60, [true]));
  });

  it("asks nothing for a number no store is lowered by, and does not save one it could not count", async () => {
    requestJson.mockResolvedValue({ stores: 0 });
    type("200");
    await waitFor(() => expect(saveButton()!.disabled).toBe(false));
    expect(notice()).toBeNull();
    fireEvent.click(saveButton()!);
    await waitFor(() => expect(save).toHaveBeenCalledWith(200, []));

    requestJson.mockRejectedValue(new Error("unreachable"));
    type("45");
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(saveButton()!.disabled).toBe(true);
  });

  it("unticks the notice when another number is typed", async () => {
    requestJson.mockResolvedValue({ stores: 1 });
    type("60");
    await waitFor(() => expect(notice()).not.toBeNull());
    fireEvent.click(notice()!);
    type("50");
    await waitFor(() => expect(requestJson).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(notice()).not.toBeNull());
    expect(notice()!.checked).toBe(false);
    expect(saveButton()!.disabled).toBe(true);
  });
});

it("reverts by saving what the store runs, never by clearing first", async () => {
  const calls = { saveSetting: vi.fn(), unsaveSetting: vi.fn(), effectiveSettings: vi.fn() };
  const at = { scope: "SETTING_SCOPE_TENANT", scopeId: TENANT } as const;
  await revertSetting(calls, TENANT, STORE, RETENTION, at, at, 120);
  expect(calls.unsaveSetting).not.toHaveBeenCalled();
  expect(calls.saveSetting).toHaveBeenCalledWith(TENANT, "retention.event_log_days", at.scope, TENANT, 120);
});
