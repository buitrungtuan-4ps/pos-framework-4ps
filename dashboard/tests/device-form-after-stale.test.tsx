// A device's form overtaken by somebody else's save (ADR-0094) saves at the version its row has now
// and names the other person's choice. The rules are `edit-after-stale.test.tsx`'s; the six forms on
// Devices share one helper, so one of them is driven here.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { DeviceProposalSummary } from "../src/api/schemas";
import { Devices } from "../src/screens/Devices";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const device = (over: Partial<DeviceProposalSummary>): DeviceProposalSummary => ({
  id: "01PRINTERAAAAAAAAAAAAAAAAA",
  store_id: STORE,
  kind: "printer",
  name: "Bar printer",
  address: "",
  connection: "usb",
  station_id: null,
  agent_device_id: null,
  drawer_attached: false,
  paper_width: null,
  cuts_paper: null,
  receipt_printer_id: null,
  receipt_language: null,
  receipt_second_language: null,
  opening_float_minor: null,
  device_class: null,
  status: "approved",
  version: "1",
  ...over,
});
const TILLS = [device({ id: "01TILLAAAAAAAAAAAAAAAAAAAA", kind: "terminal", name: "Till A" }), device({ id: "01TILLBBBBBBBBBBBBBBBBBBBB", kind: "terminal", name: "Till B" })];

const answer = () => vi.fn<(...args: unknown[]) => Promise<unknown>>();
const answers: Record<string, ReturnType<typeof answer>> = {
  listStoreDevices: answer(),
  setPrintAgent: answer(),
};

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: (_, name: string) => (...args: unknown[]) => answers[name]?.(...args) ?? Promise.resolve([]) }),
}));

const { ApiError } = await import("../src/api/client");
const stale = () => new ApiError(412, "version mismatch", "FAILED_PRECONDITION");

function mount() {
  render(() => (
    <MemoryRouter>
      <Route path="/" component={Devices} />
    </MemoryRouter>
  ));
}

const dialog = () => within(screen.getByRole("dialog"));
const save = () => fireEvent.click(dialog().getByRole("button", { name: "Save" }));

describe("a form overtaken by somebody else's save", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    answers["listStoreDevices"]!.mockResolvedValue([device({}), ...TILLS]);
    answers["setPrintAgent"]!.mockRejectedValueOnce(stale()).mockResolvedValue(undefined);
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(cleanup);

  it("saves a printer's agent at the version it has now, and names the other choice", async () => {
    mount();
    fireEvent.click(await screen.findByRole("button", { name: "Choose a POS Print Agent" }));
    fireEvent.change(dialog().getByRole("combobox"), { target: { value: TILLS[0]!.id } });
    answers["listStoreDevices"]!.mockResolvedValue([device({ agent_device_id: TILLS[1]!.id, version: "2" }), ...TILLS]);
    save();
    expect((await dialog().findByRole("alert")).textContent).toContain("(now “Till B”)");
    save();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(answers["setPrintAgent"]!.mock.calls.map((call) => call.slice(2))).toEqual([
      [TILLS[0]!.id, "1"],
      [TILLS[0]!.id, "2"],
    ]);
  });
});
