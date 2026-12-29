// The QR ordering limits editor (step 4.3; ADR-0331 decision 8) is seeded from two reads that land
// when they land: the store's drafts and what the store runs. It used to re-seed on every read, so
// a read landing after someone had typed put the old limit back, and Save draft sent the old one
// (#1936's replay run saved `per_table_limit: 10` after `7` was typed). Pinned here:
//
//   * the form opens on what the store runs, read for the store in context;
//   * it is read-only until that read has landed, so nobody types over values about to be replaced,
//     and stays so when the read fails, rather than opening on the defaults;
//   * once someone has typed, a later read does not overwrite it, and Save draft sends what is shown.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { QrEditor } from "../src/screens/settings-area/QrEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const readQrGuardrails = vi.fn();
const saveNodeDraft = vi.fn();

vi.mock("../src/api/client", () => ({
  api: { readQrGuardrails: (...args: unknown[]) => readQrGuardrails(...args) },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

/** What the store runs: none of it the defaults. */
const RUNS = { staff_confirmation_required: false, per_table_limit: 12, rate_window_secs: 120 };

function limit(): HTMLInputElement {
  return screen.getByLabelText(/^Open orders per table/) as HTMLInputElement;
}

function draft(body: object): ConfigDraft {
  return { node: "qr", body } as unknown as ConfigDraft;
}

describe("the QR limits editor", () => {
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
    readQrGuardrails.mockReturnValue(new Promise((resolve) => (land = resolve)));
    render(() => <QrEditor drafts={[]} onSaved={() => undefined} />);
    expect(readQrGuardrails).toHaveBeenCalledWith(TENANT, STORE);
    expect(limit().disabled).toBe(true);
    land(RUNS);
    await waitFor(() => expect(limit().disabled).toBe(false));
    expect(limit().value).toBe("12");
  });

  it("says when the store takes QR orders, and always open in words", async () => {
    readQrGuardrails.mockResolvedValueOnce({ ...RUNS, open_from_minute: 630, open_until_minute: 1320 });
    render(() => <QrEditor drafts={[]} onSaved={() => undefined} />);
    expect(await screen.findByText(/^Guests may order from 10:30 to 22:00/)).toBeTruthy();
    cleanup();
    readQrGuardrails.mockResolvedValueOnce(RUNS);
    render(() => <QrEditor drafts={[]} onSaved={() => undefined} />);
    expect(await screen.findByText(/always open/)).toBeTruthy();
  });

  it("keeps what was typed when a read lands after it, and saves that", async () => {
    readQrGuardrails.mockResolvedValue(RUNS);
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[]>([]);
    const onSaved = vi.fn();
    render(() => <QrEditor drafts={drafts()} onSaved={onSaved} />);
    await waitFor(() => expect(limit().value).toBe("12"));
    fireEvent.input(limit(), { target: { value: "7" } });
    // The area's drafts land late, holding another limit.
    setDrafts([draft({ ...RUNS, per_table_limit: 10 })]);
    expect(limit().value).toBe("7");
    fireEvent.click(screen.getByRole("button", { name: /Save draft/ }));
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalledTimes(1));
    expect(saveNodeDraft.mock.calls[0]?.[3]).toMatchObject({ per_table_limit: 7, rate_window_secs: 120 });
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    // Saved: the drafts re-read seeds the form with what was saved.
    setDrafts([draft({ ...RUNS, per_table_limit: 7 })]);
    expect(limit().value).toBe("7");
  });

  // Moved here from the QR ordering switch's test with the Channels & payments guardrails card (step
  // 4.9): `enabled` is the switch (ADR-0160 decision 5), so a draft of the limits never carries it,
  // even from a node written before the switch that still says `enabled: true`.
  it("saves the limits without enabled, which would be the switch", async () => {
    readQrGuardrails.mockResolvedValue({ ...RUNS, enabled: true });
    render(() => <QrEditor drafts={[]} onSaved={() => undefined} />);
    await waitFor(() => expect(limit().disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: /Save draft/ }));
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalledTimes(1));
    expect(saveNodeDraft.mock.calls[0]?.[3]).not.toHaveProperty("enabled");
    expect(saveNodeDraft.mock.calls[0]?.[3]).toMatchObject({ per_table_limit: 12 });
  });

  it("stays read-only and says so when what the store runs cannot be read", async () => {
    readQrGuardrails.mockRejectedValue(new Error("network down"));
    render(() => <QrEditor drafts={[]} onSaved={() => undefined} />);
    await screen.findByText(/could not be read/);
    expect(screen.queryByText(/network down/)).toBeNull();
    expect(limit().disabled).toBe(true);
    expect((screen.getByRole("button", { name: /Save draft/ }) as HTMLButtonElement).disabled).toBe(true);
  });
});
