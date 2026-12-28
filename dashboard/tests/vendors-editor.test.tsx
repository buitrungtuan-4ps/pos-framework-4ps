// The Delivery app policies editor (step 4.3; ADR-0331 decision 8) is seeded from two reads that
// land when they land: the store's drafts and what the store runs. It used to read what the store
// runs with no store (refused, and the refusal hidden, so a store with no draft opened on no
// policies at all) and to re-seed on every read, so a read landing after someone had typed put the
// old policy back. Pinned here, as for the QR editor (`qr-editor.test.tsx`):
//
//   * the form opens on what the store runs, read for the store in context;
//   * it is read-only until that read has landed, and stays so when it fails, rather than opening
//     on no policies;
//   * once someone has typed, a later read does not overwrite it, and Save draft sends what is shown.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { VendorsEditor } from "../src/screens/settings-area/VendorsEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const readVendorPolicies = vi.fn();
const saveNodeDraft = vi.fn();

vi.mock("../src/api/client", () => ({
  api: { readVendorPolicies: (...args: unknown[]) => readVendorPolicies(...args) },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

const POLICY = { vendor: "app-one", enabled: true, availability: "VENDOR_AVAILABILITY_OPEN", prep_minutes: 15, suppressed_items: [] };
/** What the store runs: one policy. */
const RUNS = { policies: [POLICY] };

const prep = () => screen.getByLabelText(/^Prep minutes/) as HTMLInputElement;

function draft(body: object): ConfigDraft {
  return { node: "vendors", body } as unknown as ConfigDraft;
}

describe("the delivery app policies editor", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    saveNodeDraft.mockResolvedValue({});
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(cleanup);

  it("opens on what the store runs, and is read-only until it is known", async () => {
    let land: (value: unknown) => void = () => undefined;
    readVendorPolicies.mockReturnValue(new Promise((resolve) => (land = resolve)));
    render(() => <VendorsEditor drafts={[]} onSaved={() => undefined} />);
    expect(readVendorPolicies).toHaveBeenCalledWith(TENANT, STORE);
    expect((screen.getByRole("button", { name: /Save draft/ }) as HTMLButtonElement).disabled).toBe(true);
    land(RUNS);
    await waitFor(() => expect(prep().value).toBe("15"));
    expect(prep().disabled).toBe(false);
    expect((screen.getByRole("button", { name: /Save draft/ }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("keeps what was typed when a read lands after it, and saves that", async () => {
    readVendorPolicies.mockResolvedValue(RUNS);
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[]>([]);
    const onSaved = vi.fn();
    render(() => <VendorsEditor drafts={drafts()} onSaved={onSaved} />);
    await waitFor(() => expect(prep().value).toBe("15"));
    fireEvent.input(prep(), { target: { value: "20" } });
    // The area's drafts land late, holding another prep time.
    setDrafts([draft({ policies: [{ ...POLICY, prep_minutes: 10 }] })]);
    expect(prep().value).toBe("20");
    fireEvent.click(screen.getByRole("button", { name: /Save draft/ }));
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalledTimes(1));
    expect(saveNodeDraft.mock.calls[0]?.slice(2)).toEqual(["vendors", { policies: [{ ...POLICY, prep_minutes: 20 }] }]);
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    // Saved: the drafts re-read seeds the form with what was saved.
    setDrafts([draft({ policies: [{ ...POLICY, prep_minutes: 20 }] })]);
    expect(prep().value).toBe("20");
  });

  // Moved here from the Channels & payments screen's test with its vendor card (step 4.9): the
  // `vendors` node also carries ADR-0215's delivery connections, which Integrations writes.
  it("says a node in the integrations shape is Integrations', and offers no save over it", async () => {
    readVendorPolicies.mockResolvedValue({ vendors: [{ vendor_id: "01J0000000000000000000VEN1", display_name: "Sandbox delivery" }] });
    render(() => <VendorsEditor drafts={[]} onSaved={() => undefined} />);
    await screen.findByText(/delivery apps are set on the Integrations screen/);
    expect(screen.queryByText(/TypeError|Cannot read properties/)).toBeNull();
    expect((screen.getByRole("button", { name: /Save draft/ }) as HTMLButtonElement).disabled).toBe(true);
    expect(saveNodeDraft).not.toHaveBeenCalled();
  });

  it("stays read-only and says so when what the store runs cannot be read", async () => {
    readVendorPolicies.mockRejectedValue(new Error("network down"));
    render(() => <VendorsEditor drafts={[]} onSaved={() => undefined} />);
    await screen.findByText(/could not be read/);
    expect(screen.queryByText(/network down/)).toBeNull();
    expect((screen.getByRole("button", { name: /Save draft/ }) as HTMLButtonElement).disabled).toBe(true);
  });
});
