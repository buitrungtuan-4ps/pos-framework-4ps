// The Alerts list names the chain and the store each alert is about from the alert itself. It used to read
// every chain's whole store list for them, again with every poll.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";

const listStores = vi.fn(() => Promise.resolve([]));
const listTenants = vi.fn(() => Promise.resolve([]));
const alert = (id: string, more: Record<string, unknown>) => ({
  id,
  tenant_id: "01KTENANT000000000000000PF",
  tenant_name: null,
  store_name: null,
  kind: "store_offline",
  dedup_key: id,
  severity: "warning",
  summary: "made up",
  detail: {},
  first_seen_at_ms: 1,
  last_seen_at_ms: 1,
  resolved_at_ms: null,
  acknowledged_at_ms: null,
  ...more,
});

vi.mock("../src/api/client", () => ({
  api: {
    listAlerts: () =>
      Promise.resolve([
        alert("a", { store_name: "Fake store", detail: { store_id: "01KSTORE0000000000000000BT" } }),
        alert("b", { tenant_name: "Fake chain" }),
      ]),
    listStores: () => listStores(),
    listTenants: () => listTenants(),
  },
  ApiError: class ApiError extends Error {},
}));

import { Alerts } from "../src/screens/Alerts";

afterEach(cleanup);

it("names what an alert is about without reading a chain's stores", async () => {
  render(() => <Alerts />);
  expect((await screen.findAllByText(/Fake store/)).length).toBeGreaterThan(0);
  expect(screen.getAllByText(/Fake chain/).length).toBeGreaterThan(0);
  expect(listStores).not.toHaveBeenCalled();
  expect(listTenants).not.toHaveBeenCalled();
});
