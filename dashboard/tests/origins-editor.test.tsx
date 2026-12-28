// The "Allowed origins" group's editor (step 4.9; ADR-0343): `origins` saved as the store's draft.
// Pinned here:
//
//   * it opens on what the store runs, read for the store in context, and is read-only until that
//     read lands, and for good when it fails;
//   * a draft that names a list wins, and an absent node opens empty (same-origin only), pre-filling
//     nothing;
//   * Save draft sends the rows trimmed, an empty row dropped, an empty list allowed;
//   * a row being typed in keeps focus, and no more rows than the cloud takes can be added.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { MAX_ORIGINS, OriginsEditor, originsBody } from "../src/screens/settings-area/OriginsEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const readOrigins = vi.fn();
const saveNodeDraft = vi.fn();

vi.mock("../src/api/client", () => ({
  api: { readOrigins: (...args: unknown[]) => readOrigins(...args) },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

const fields = () => screen.queryAllByLabelText(/^Origin/) as HTMLInputElement[];
const save = () => screen.getByRole("button", { name: "Save draft" }) as HTMLButtonElement;

describe("the allowed origins editor", () => {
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
    readOrigins.mockReturnValue(new Promise((resolve) => (land = resolve)));
    render(() => <OriginsEditor drafts={[]} onSaved={() => undefined} />);
    expect(readOrigins).toHaveBeenCalledWith(TENANT, STORE);
    expect(save().disabled).toBe(true);
    land({ allowed: ["https://app.example.test"] });
    await waitFor(() => expect(save().disabled).toBe(false));
    expect(fields().map((field) => field.value)).toEqual(["https://app.example.test"]);
  });

  it("stays shut when the store's list cannot be read", async () => {
    readOrigins.mockRejectedValue(new Error("offline"));
    render(() => <OriginsEditor drafts={[]} onSaved={() => undefined} />);
    expect(await screen.findByText(/could not be read for this store/)).toBeTruthy();
    expect(save().disabled).toBe(true);
  });

  it("opens on a draft's list, and on nothing for a store that never published one", async () => {
    readOrigins.mockResolvedValue(null);
    const draft = { node: "origins", body: { allowed: ["https://shell.example.test"] } } as unknown as ConfigDraft;
    render(() => <OriginsEditor drafts={[draft]} onSaved={() => undefined} />);
    await waitFor(() => expect(fields().map((field) => field.value)).toEqual(["https://shell.example.test"]));

    cleanup();
    render(() => <OriginsEditor drafts={[]} onSaved={() => undefined} />);
    await waitFor(() => expect(save().disabled).toBe(false));
    expect(fields()).toEqual([]);
  });

  it("saves the rows trimmed, without an abandoned one, and keeps focus while typing", async () => {
    readOrigins.mockResolvedValue({ allowed: [] });
    render(() => <OriginsEditor drafts={[]} onSaved={() => undefined} />);
    await waitFor(() => expect(save().disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: "Add origin" }));
    fireEvent.click(screen.getByRole("button", { name: "Add origin" }));
    const [first] = fields();
    first?.focus();
    fireEvent.input(first as HTMLInputElement, { target: { value: "  https://app.example.test " } });
    expect(document.activeElement).toBe(fields()[0]);
    fireEvent.click(save());
    await waitFor(() =>
      expect(saveNodeDraft).toHaveBeenCalledWith(TENANT, STORE, "origins", { allowed: ["https://app.example.test"] }),
    );
  });

  it("saves an empty list, which withdraws every second origin once applied", async () => {
    readOrigins.mockResolvedValue({ allowed: ["https://app.example.test"] });
    render(() => <OriginsEditor drafts={[]} onSaved={() => undefined} />);
    await waitFor(() => expect(fields()).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    fireEvent.click(save());
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalledWith(TENANT, STORE, "origins", { allowed: [] }));
  });

  it("offers no more rows than the cloud takes", async () => {
    readOrigins.mockResolvedValue({ allowed: Array.from({ length: MAX_ORIGINS }, (_, at) => `https://s${at}.example.test`) });
    render(() => <OriginsEditor drafts={[]} onSaved={() => undefined} />);
    await waitFor(() => expect(fields()).toHaveLength(MAX_ORIGINS));
    expect((screen.getByRole("button", { name: "Add origin" }) as HTMLButtonElement).disabled).toBe(true);
    expect(originsBody([" a ", "", "  "])).toEqual(["a"]);
  });
});
