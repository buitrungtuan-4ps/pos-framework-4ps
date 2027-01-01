// A printer is added to the store in context by its address (nothing finds one on the network), and
// its approval opens at once, because how it is attached and what it prints is still to be said.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { Devices } from "../src/screens/Devices";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const PRINTER = { id: "01PRINTERAAAAAAAAAAAAAAAAA", store_id: STORE, kind: "printer", name: "Counter", address: "192.168.1.50:9100" };

const requestJson = vi.fn();
const approveDevice = vi.fn();
const listStoreDevices = vi.fn();
let proposals: unknown[] = [];

vi.mock("../src/api/client", () => ({
  requestJson: (...args: unknown[]) => requestJson(...args),
  api: new Proxy(
    {
      listProposals: () => Promise.resolve(proposals),
      listStoreDevices: (...args: unknown[]) => listStoreDevices(...args),
      approveDevice: (...args: unknown[]) => approveDevice(...args),
    } as Record<string, unknown>,
    { get: (own, name: string) => own[name] ?? (() => Promise.resolve([])) },
  ),
  ApiError: class ApiError extends Error {},
}));

beforeEach(() => {
  vi.clearAllMocks();
  proposals = [];
  listStoreDevices.mockResolvedValue([]);
  approveDevice.mockResolvedValue({});
  selectTenant(TENANT, "Demo");
  selectStore(STORE, "Ben Thanh");
});
afterEach(cleanup);

const dialog = () => within(screen.getByRole("dialog"));

it("adds a printer by its address, then asks how it is attached", async () => {
  requestJson.mockImplementation((method: string) => {
    if (method !== "POST") return Promise.resolve([]);
    proposals = [PRINTER];
    return Promise.resolve({ id: PRINTER.id, status: "pending" });
  });
  render(() => <Devices />);
  fireEvent.click(screen.getByRole("button", { name: "Add a printer" }));

  fireEvent.click(dialog().getByRole("button", { name: "Create" }));
  await dialog().findByText("A name and an address are required.");
  expect(requestJson).not.toHaveBeenCalledWith("POST", expect.anything(), expect.anything());

  fireEvent.input(dialog().getByLabelText("Name"), { target: { value: " Counter " } });
  fireEvent.input(dialog().getByLabelText("Address"), { target: { value: " 192.168.1.50:9100 " } });
  fireEvent.click(dialog().getByRole("button", { name: "Create" }));

  await screen.findByRole("heading", { name: "Approve this device" });
  expect(requestJson).toHaveBeenCalledWith("POST", "/admin/devices/printers", {
    tenant_id: TENANT,
    store_id: STORE,
    name: "Counter",
    address: "192.168.1.50:9100",
  });

  // Approved, the store's own printer list is read again, so the printer shows there at once.
  const reads = listStoreDevices.mock.calls.length;
  fireEvent.click(dialog().getByRole("button", { name: "Approve" }));
  await waitFor(() => expect(approveDevice).toHaveBeenCalledWith(TENANT, PRINTER.id, "network", undefined));
  await waitFor(() => expect(listStoreDevices.mock.calls.length).toBeGreaterThan(reads));
});
