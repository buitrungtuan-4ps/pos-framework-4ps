// The Sales channels and payment methods editor (step 4.3; ADR-0331 decision 8) is seeded from two
// reads that land when they land: the store's drafts and what the store runs. It used to read what
// the store runs with no store (refused, and the refusal hidden, so it always opened on everything
// allowed) and to re-seed on every read, so a read landing after someone had ticked a box put the
// old list back. Pinned here, as for the QR editor (`qr-editor.test.tsx`):
//
//   * the form opens on what the store runs, read for the store in context;
//   * it is read-only until that read has landed, and stays so when it fails, rather than opening
//     on everything allowed (the Channels & payments screen's cards refused the same way);
//   * once someone has changed a node, a later read does not overwrite it, Save draft sends what is
//     shown, and saving one node does not hand the other's unsaved change back to the reads.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { ChannelsTenderEditor } from "../src/screens/settings-area/ChannelsTenderEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const readChannels = vi.fn();
const readTender = vi.fn();
const effectiveConfig = vi.fn();
const saveNodeDraft = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    readChannels: (...args: unknown[]) => readChannels(...args),
    readTender: (...args: unknown[]) => readTender(...args),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
  },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

/** What the store runs: dine-in only, cash only; not the everything-allowed fallback. */
const CHANNELS = { enabled: ["SALES_CHANNEL_DINE_IN"] };
const TENDER = { accepted: ["PAYMENT_METHOD_CASH"] };

const box = (name: string) => screen.getByRole("checkbox", { name }) as HTMLInputElement;
const saveButtons = () => screen.getAllByRole("button", { name: /Save draft/ });

function draft(node: string, body: object): ConfigDraft {
  return { node, body } as unknown as ConfigDraft;
}

describe("the channels and payment methods editor", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    saveNodeDraft.mockResolvedValue({});
    effectiveConfig.mockResolvedValue({});
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(cleanup);

  it("opens on what the store runs, and is read-only until it is known", async () => {
    let land: (value: unknown) => void = () => undefined;
    readChannels.mockReturnValue(new Promise((resolve) => (land = resolve)));
    readTender.mockResolvedValue(TENDER);
    render(() => <ChannelsTenderEditor drafts={[]} onSaved={() => undefined} />);
    expect(readChannels).toHaveBeenCalledWith(TENANT, STORE);
    expect(readTender).toHaveBeenCalledWith(TENANT, STORE);
    expect(box("Takeaway").disabled).toBe(true);
    expect(box("Card").disabled).toBe(true);
    expect(saveButtons().every((button) => (button as HTMLButtonElement).disabled)).toBe(true);
    land(CHANNELS);
    await waitFor(() => expect(box("Takeaway").disabled).toBe(false));
    expect(box("Dine-in").checked).toBe(true);
    expect(box("Takeaway").checked).toBe(false);
    expect(box("Cash").checked).toBe(true);
    expect(box("Card").checked).toBe(false);
  });

  it("keeps what was ticked when a read lands after it, and saves that", async () => {
    readChannels.mockResolvedValue(CHANNELS);
    readTender.mockResolvedValue(TENDER);
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[]>([]);
    const onSaved = vi.fn();
    render(() => <ChannelsTenderEditor drafts={drafts()} onSaved={onSaved} />);
    await waitFor(() => expect(box("Takeaway").disabled).toBe(false));
    fireEvent.click(box("Takeaway"));
    fireEvent.click(box("Card"));
    // The area's drafts land late, holding other lists.
    setDrafts([draft("channels", CHANNELS), draft("tender", TENDER)]);
    expect(box("Takeaway").checked).toBe(true);
    expect(box("Card").checked).toBe(true);
    // Save the channels only.
    fireEvent.click(saveButtons()[0] as HTMLElement);
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalledTimes(1));
    expect(saveNodeDraft.mock.calls[0]?.slice(2)).toEqual(["channels", { enabled: ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_TAKEAWAY"] }]);
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
    // The drafts re-read: the saved channels seed their form; the unsaved payment change stays.
    setDrafts([draft("channels", { enabled: ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_TAKEAWAY"] }), draft("tender", TENDER)]);
    expect(box("Takeaway").checked).toBe(true);
    expect(box("Card").checked).toBe(true);
  });

  // Moved here from the QR ordering switch's test with the Channels & payments channels card (step
  // 4.9): the QR channel follows the switch, so it is shown, never a second switch.
  it("shows the QR channel without offering it, and offers the QR payment method", async () => {
    readChannels.mockResolvedValue({ enabled: ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"] });
    readTender.mockResolvedValue(null);
<<<<<<< HEAD
    effectiveConfig.mockResolvedValue({ capabilities: { qr_ordering_enabled: true } });
=======
    effectiveConfig.mockResolvedValue({ qr_ordering_enabled: true });
>>>>>>> origin/main
    render(() => <ChannelsTenderEditor drafts={[]} onSaved={() => undefined} />);
    await waitFor(() => expect(box("Dine-in").disabled).toBe(false));
    const [channelBox, tenderBox] = screen.getAllByRole("checkbox", { name: "QR" }) as HTMLInputElement[];
    expect(channelBox?.disabled).toBe(true);
    expect(channelBox?.checked).toBe(true);
    expect(tenderBox?.disabled).toBe(false);
  });

  it("shows QR off on a new store, whose list allows everything, until the switch is on", async () => {
    readChannels.mockResolvedValue(null);
    readTender.mockResolvedValue(null);
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[]>([]);
    render(() => <ChannelsTenderEditor drafts={drafts()} onSaved={() => undefined} />);
    await waitFor(() => expect(box("Dine-in").disabled).toBe(false));
    const qr = () => screen.getAllByRole("checkbox", { name: "QR" })[0] as HTMLInputElement;
    expect(box("Dine-in").checked).toBe(true);
    expect(qr().checked).toBe(false);
<<<<<<< HEAD
    setDrafts([draft("capabilities", { qr_ordering_enabled: true })]);
=======
    setDrafts([draft("capabilities", { flags: { qr_ordering_enabled: true } })]);
>>>>>>> origin/main
    expect(qr().checked).toBe(true);
  });

  it("stays read-only and says so when what the store runs cannot be read", async () => {
    readChannels.mockResolvedValue(CHANNELS);
    readTender.mockRejectedValue(new Error("network down"));
    render(() => <ChannelsTenderEditor drafts={[]} onSaved={() => undefined} />);
    await screen.findByText(/could not be read/);
    expect(screen.queryByText(/network down/)).toBeNull();
    expect(box("Takeaway").disabled).toBe(true);
    expect(box("Card").disabled).toBe(true);
    expect(saveButtons().every((button) => (button as HTMLButtonElement).disabled)).toBe(true);
  });
});
