// The Features editor (step 4.3; ADR-0331 decision 8) draws the capability form over what the store
// runs and the store's draft, two reads that land when they land. It used to read what the store
// runs with no store (refused, and the refusal hidden, so the switches diffed against nothing and
// opened on the defaults) and the form re-seeded on every read, so a drafts re-read landing after
// someone had flipped a switch flipped it back. Pinned here, as for the QR editor
// (`qr-editor.test.tsx`):
//
//   * the form opens on what the store runs, read for the store in context, and is not drawn until
//     that read has landed;
//   * once someone has flipped a switch, a later read does not flip it back, and Save draft sends
//     what is shown.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { CapabilitiesEditor } from "../src/screens/settings-area/CapabilitiesEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const CATALOGUE = {
  flags: [
    { key: "tables_enabled", default_on: true, description: "Table service", offered: true },
    { key: "tips_enabled", default_on: true, description: "Tips", offered: true },
  ],
  presets: [],
  rules: [],
};

const capabilityCatalogue = vi.fn();
const effectiveConfig = vi.fn();
const saveNodeDraft = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    capabilityCatalogue: () => capabilityCatalogue(),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
  },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  listConfigDrafts: () => Promise.resolve([]),
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

/** What the store runs: tips off, which is not the default. */
const RUNS = { tables_enabled: true, tips_enabled: false };

const tips = () => screen.getByRole("checkbox", { name: "Tips" }) as HTMLInputElement;

function draft(flags: Record<string, boolean>): ConfigDraft {
  return { node: "capabilities", body: { flags } } as unknown as ConfigDraft;
}

describe("the features editor", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    capabilityCatalogue.mockResolvedValue(CATALOGUE);
    saveNodeDraft.mockResolvedValue({});
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(cleanup);

  it("opens on what the store runs, and is not drawn until it is known", async () => {
    let land: (value: unknown) => void = () => undefined;
    effectiveConfig.mockReturnValue(new Promise((resolve) => (land = resolve)));
    render(() => <CapabilitiesEditor drafts={[]} onSaved={() => undefined} />);
    expect(effectiveConfig).toHaveBeenCalledWith(TENANT, STORE);
    expect(screen.queryByRole("checkbox", { name: "Tips" })).toBeNull();
    land(RUNS);
    await waitFor(() => expect(screen.queryByRole("checkbox", { name: "Tips" })).not.toBeNull());
    expect(tips().checked).toBe(false);
  });

  it("keeps a flipped switch when a read lands after it, and saves that", async () => {
    effectiveConfig.mockResolvedValue(RUNS);
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[]>([]);
    const onSaved = vi.fn();
    render(() => <CapabilitiesEditor drafts={drafts()} onSaved={onSaved} />);
    await waitFor(() => expect(screen.queryByRole("checkbox", { name: "Tips" })).not.toBeNull());
    fireEvent.click(tips());
    expect(tips().checked).toBe(true);
    // The area's drafts land late, holding tips off.
    setDrafts([draft({ tables_enabled: true, tips_enabled: false })]);
    expect(tips().checked).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /Save draft/ }));
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalledTimes(1));
    expect(saveNodeDraft.mock.calls[0]?.slice(2)).toEqual(["capabilities", { flags: { tables_enabled: true, tips_enabled: true } }]);
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    // Saved: the drafts re-read seeds the form with what was saved.
    setDrafts([draft({ tables_enabled: true, tips_enabled: true })]);
    expect(tips().checked).toBe(true);
  });

  it("says so and draws no switch when what the store runs could not be read", async () => {
    effectiveConfig.mockRejectedValue(new Error("no answer"));
    render(() => <CapabilitiesEditor drafts={[]} onSaved={() => undefined} />);
    expect(await screen.findByText(/could not be read, so this form cannot be edited/)).toBeTruthy();
    expect(screen.queryByRole("checkbox", { name: "Tips" })).toBeNull();
  });
});
