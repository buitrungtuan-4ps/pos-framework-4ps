// A delivery connection with no answer URL is a fair set-up, and its vendor can never hear that an order
// was refused (ADR-0377 decision 4): the screen says so on that row, and on no other.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { Integrations } from "../src/screens/Integrations";
import { setStoreId, setTenantId } from "../src/state/session";

const listProviders = vi.fn();
const listConnections = vi.fn();

vi.mock("../src/api/client", () => ({
  api: { listProviders: () => listProviders(), listConnections: () => listConnections() },
  ApiError: class ApiError extends Error {
    details: unknown[] = [];
  },
}));
vi.mock("../src/api/cell", () => ({ getCell: () => Promise.resolve({ home_country: "VN" }) }));

const provider = (provider_id: string, family: string) => ({ provider_id, family, name_key: provider_id, sandbox: false, fields: [] });

const connection = (id: string, provider_id: string, settings: Record<string, string>) => ({
  connection_id: id,
  provider_id,
  scope_level: "CONNECTION_SCOPE_TENANT",
  display_name: id,
  enabled: true,
  settings,
  secrets_set: [],
  processing_country: null,
  processing_outside_cell: false,
  etag: '"1"',
});

beforeEach(() => {
  localStorage.clear();
  setTenantId("01M22190WCY5PS7KCA7ET7H679");
  setStoreId("");
  listProviders.mockResolvedValue({
    providers: [provider("delivery.test", "INTEGRATION_FAMILY_DELIVERY"), provider("einvoice.test", "INTEGRATION_FAMILY_E_INVOICE")],
  });
});

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("says which delivery vendor cannot be told of a refusal", async () => {
  listConnections.mockResolvedValue([
    connection("Silent app", "delivery.test", {}),
    connection("Answered app", "delivery.test", { answer_url: "https://vendor.example/answers" }),
    connection("Invoices", "einvoice.test", {}),
  ]);
  render(() => (
    <MemoryRouter>
      <Route path="/" component={Integrations} />
    </MemoryRouter>
  ));
  const notes = await screen.findAllByText(/cannot be told that an order was refused/);
  expect(notes).toHaveLength(1);
  expect(notes[0]?.closest("tr")?.textContent).toContain("Silent app");
  expect(screen.getByText("Answered app")).toBeTruthy();
});
