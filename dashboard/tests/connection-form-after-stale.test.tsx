// The connection form overtaken by somebody else's save (ADR-0094). The rules are
// `edit-after-stale.test.tsx`'s; what is this form's own is pinned here:
//
//   * a connection's settings move one by one, so a colleague's address is not undone by somebody
//     who only changed the account;
//   * a connection moved to another vendor drops the settings and secrets typed for the old one.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Connection } from "../src/api/schemas";
import { Integrations } from "../src/screens/Integrations";
import { selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";

const VENDOR = {
  provider_id: "vendor.one",
  family: "INTEGRATION_FAMILY_E_INVOICE",
  name_key: "",
  sandbox: false,
  capabilities: [],
  countries: [],
  runs_on: "",
  fields: [
    { key: "base", kind: "SETTING_KIND_TEXT", label_key: "", required: false },
    { key: "account", kind: "SETTING_KIND_TEXT", label_key: "", required: false },
  ],
};
const CONNECTION = {
  connection_id: "01M2219QK4T3W6Z0Y8FBQ2X5MV",
  provider_id: "vendor.one",
  scope_level: "CONNECTION_SCOPE_TENANT",
  display_name: "E-invoices",
  enabled: true,
  settings: { base: "https://one.example.test", account: "A" },
  secrets_set: [],
  processing_outside_cell: false,
  etag: "1",
} as unknown as Connection;

const answer = () => vi.fn<(...args: unknown[]) => Promise<unknown>>();
const answers: Record<string, ReturnType<typeof answer>> = {
  listConnections: answer(),
  updateConnection: answer(),
  listProviders: answer(),
};

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: (_, name: string) => (...args: unknown[]) => answers[name]?.(...args) ?? Promise.resolve([]) }),
}));
vi.mock("../src/api/cell", () => ({ getCell: () => Promise.resolve({ home_country: "VN" }) }));

const { ApiError } = await import("../src/api/client");
const stale = () => new ApiError(412, "version mismatch", "FAILED_PRECONDITION");

function mount() {
  render(() => (
    <MemoryRouter>
      <Route path="/" component={Integrations} />
    </MemoryRouter>
  ));
}

const dialog = () => within(screen.getByRole("dialog"));
const save = () => fireEvent.click(dialog().getByRole("button", { name: "Save" }));

/** Opens the one connection's editor. */
async function openConnection() {
  const row = (await screen.findByText("E-invoices", { selector: "td, td *" })).closest("tr")!;
  const actions = within(row).queryByRole("button", { name: "Actions" });
  if (actions) {
    fireEvent.click(actions);
  }
  fireEvent.click(within(row).getByRole("button", { name: "Edit" }));
  await screen.findByRole("dialog");
}

describe("a form overtaken by somebody else's save", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    answers["listConnections"]!.mockResolvedValue([CONNECTION]);
    answers["listProviders"]!.mockResolvedValue({ providers: [VENDOR, { ...VENDOR, provider_id: "vendor.two" }] });
    answers["updateConnection"]!.mockRejectedValueOnce(stale()).mockResolvedValue(undefined);
    selectTenant(TENANT, "Demo Pizza Vietnam");
  });
  afterEach(cleanup);

  it("keeps a colleague's setting beside the one typed here", async () => {
    mount();
    await openConnection();
    fireEvent.input(dialog().getByLabelText(/^account/), { target: { value: "B" } });
    answers["listConnections"]!.mockResolvedValue([{ ...CONNECTION, settings: { base: "https://two.example.test", account: "A" }, etag: "2" }]);
    save();
    expect((await dialog().findByRole("alert")).textContent).toContain("base (now “https://two.example.test”)");
    save();
    await waitFor(() => expect(answers["updateConnection"]).toHaveBeenCalledTimes(2));
    const [, , etag, input] = answers["updateConnection"]!.mock.calls[1]!;
    expect(etag).toBe("2");
    expect(input).toMatchObject({ settings: { base: "https://two.example.test", account: "B" } });
  });

  it("drops what was typed for a vendor the connection no longer has", async () => {
    mount();
    await openConnection();
    fireEvent.input(dialog().getByLabelText(/^account/), { target: { value: "B" } });
    answers["listConnections"]!.mockResolvedValue([{ ...CONNECTION, provider_id: "vendor.two", settings: {}, etag: "2" }]);
    save();
    expect((await dialog().findByRole("alert")).textContent).toContain("Provider (now “vendor.two”)");
    save();
    await waitFor(() => expect(answers["updateConnection"]).toHaveBeenCalledTimes(2));
    expect(answers["updateConnection"]!.mock.calls[1]![3]).toMatchObject({ provider_id: "vendor.two", settings: {}, secrets: {} });
  });
});
