// QR ordering is one switch (ADR-0160 decision 5).
//
// The capability flag `qr_ordering_enabled` decides whether a store takes a guest's QR order, and the
// cloud makes `qr.enabled` and the QR sales channel follow it. This console offers it in one place,
// the Settings area's QR ordering group since step 4.9, and these pin the ways it could go back to
// offering three, or lose a switch to the other editor of the same draft:
//
//   * the switch shows the store's effective document: off when the document does not set it,
//     whatever `qr.enabled` says, because off is what the edge and the guest intake read then; a
//     draft that names it wins;
//   * it saves the capability flag into the store's one `capabilities` draft, and it and the
//     Features form each MERGE their switches into that draft, in either order, so neither
//     overwrites the other's (ADR-0331 decision 1: one draft per store and node);
//   * the capability form (the Features group) leaves the switch out, so a preset, which names no QR
//     flag, cannot switch a store's QR ordering off;
//   * the QR limits and the channel list never carry `enabled` (`qr-editor.test.tsx`,
//     `channels-tender-editor.test.tsx`).

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { mergedFlags } from "../src/lib/capability-draft";
import { CapabilitiesEditor } from "../src/screens/settings-area/CapabilitiesEditor";
import { QrSwitchEditor } from "../src/screens/settings-area/QrSwitchEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza Vietnam" };
const STORE = { id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Ginza" };

const CATALOGUE = {
  flags: [
    { key: "tables_enabled", default_on: true, description: "Table service" },
    { key: "tips_enabled", default_on: true, description: "Tips" },
    { key: "pay_first_enabled", default_on: false, description: "Pay first" },
    { key: "qr_ordering_enabled", default_on: false, description: "Guest QR ordering" },
  ],
  presets: [{ id: "full_service", keys: ["tables_enabled", "tips_enabled"] }],
  rules: [],
};

const effectiveConfig = vi.fn();

/**
 * The cloud's drafts, one row per store and node, a save replacing the row whole: the shape
 * ADR-0331 decision 1 gives `config_node_drafts`, which is what makes the merge necessary.
 */
const drafts = new Map<string, ConfigDraft>();
const requestJson = vi.fn(async (method: string, path: string, body?: Record<string, unknown>) => {
  if (method === "GET" && path.startsWith("/admin/config/drafts")) {
    return { drafts: [...drafts.values()] };
  }
  if (method === "PUT" && path === "/admin/config/capabilities") {
    expect(body?.["publish"]).toBe(false);
    const row = { node: "capabilities", body: { flags: body?.["flags"] }, save_time: "2026-12-28T00:00:00Z", stale: false };
    drafts.set("capabilities", row as unknown as ConfigDraft);
    return row;
  }
  throw new Error(`unexpected ${method} ${path}`);
});

vi.mock("../src/api/client", () => ({
  api: {
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    capabilityCatalogue: () => Promise.resolve(CATALOGUE),
  },
  requestJson: (...args: [string, string, Record<string, unknown>?]) => requestJson(...args),
  requestVoid: vi.fn(),
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

/** The flags the store's one `capabilities` draft holds. */
const heldFlags = () => (drafts.get("capabilities")?.body as { flags: Record<string, boolean> } | undefined)?.flags;

/** The QR switch, once the editor has read the store. */
async function qrSwitch(): Promise<HTMLElement> {
  const found = await screen.findByRole("switch", { name: "QR ordering" });
  await waitFor(() => expect(found.hasAttribute("disabled")).toBe(false));
  return found;
}

async function saveQr(on: boolean) {
  render(() => <QrSwitchEditor drafts={[...drafts.values()]} onSaved={() => undefined} />);
  const found = await qrSwitch();
  if ((found.getAttribute("aria-checked") === "true") !== on) {
    fireEvent.click(found);
  }
  fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
  await waitFor(() => expect(heldFlags()?.["qr_ordering_enabled"]).toBe(on));
  cleanup();
}

async function saveFeatures(tips: boolean) {
  render(() => <CapabilitiesEditor drafts={[...drafts.values()]} onSaved={() => undefined} />);
  const box = (await screen.findByRole("checkbox", { name: "Tips" })) as HTMLInputElement;
  if (box.checked !== tips) {
    fireEvent.click(box);
  }
  fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
  await waitFor(() => expect(heldFlags()?.["tips_enabled"]).toBe(tips));
  cleanup();
}

describe("QR ordering's one switch", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    drafts.clear();
    effectiveConfig.mockResolvedValue({ tables_enabled: true, tips_enabled: true });
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  it("shows the switch as the store runs it, and off where only qr.enabled says on", async () => {
    effectiveConfig.mockResolvedValue({ qr: { enabled: true } });
    render(() => <QrSwitchEditor drafts={[]} onSaved={() => undefined} />);
    expect((await qrSwitch()).getAttribute("aria-checked")).toBe("false");

    cleanup();
    effectiveConfig.mockResolvedValue({ qr_ordering_enabled: true });
    render(() => <QrSwitchEditor drafts={[]} onSaved={() => undefined} />);
    expect((await qrSwitch()).getAttribute("aria-checked")).toBe("true");
  });

  it("opens on a draft that names the switch", async () => {
    effectiveConfig.mockResolvedValue({ qr_ordering_enabled: true });
    const draft = { node: "capabilities", body: { flags: { qr_ordering_enabled: false } } } as unknown as ConfigDraft;
    render(() => <QrSwitchEditor drafts={[draft]} onSaved={() => undefined} />);
    expect((await qrSwitch()).getAttribute("aria-checked")).toBe("false");
  });

  it("warns when switched on with nothing priced for QR guests", async () => {
    render(() => <QrSwitchEditor drafts={[]} onSaved={() => undefined} />);
    fireEvent.click(await qrSwitch());
    expect(await screen.findByText(/prices nothing for QR guests/)).toBeTruthy();
  });

  it("keeps the Features draft's switches when the QR switch is saved after them", async () => {
    await saveFeatures(false);
    await saveQr(true);
    expect(heldFlags()).toEqual({ tables_enabled: true, tips_enabled: false, pay_first_enabled: false, qr_ordering_enabled: true });
  });

  it("keeps the QR switch when the Features form is saved after it", async () => {
    await saveQr(true);
    await saveFeatures(false);
    expect(heldFlags()).toEqual({ qr_ordering_enabled: true, tables_enabled: true, tips_enabled: false, pay_first_enabled: false });
  });

  it("lets a later save of the same switch win, and leaves the other editor's alone", async () => {
    await saveQr(true);
    await saveFeatures(false);
    await saveQr(false);
    await saveFeatures(true);
    expect(heldFlags()).toEqual({ qr_ordering_enabled: false, tables_enabled: true, tips_enabled: true, pay_first_enabled: false });
    expect(mergedFlags(null, { tips_enabled: true })).toEqual({ tips_enabled: true });
  });

  it("leaves the switch out of the capability form and its presets", async () => {
    effectiveConfig.mockResolvedValue({ qr_ordering_enabled: true, tables_enabled: true });
    render(() => <CapabilitiesEditor drafts={[]} onSaved={() => undefined} />);
    // Each switch by its name (UX Phase 1): Table service is drawn, QR ordering is not.
    await screen.findByRole("checkbox", { name: "Table service" });
    expect(screen.queryByText("qr_ordering_enabled")).toBeNull();
    expect(screen.queryByRole("checkbox", { name: "QR ordering" })).toBeNull();
    expect(screen.getByText(/QR ordering is switched in Settings, in the QR ordering group/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Full service" }));
    fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
    await waitFor(() => expect(heldFlags()).toBeDefined());
    expect(heldFlags()).toEqual({ tables_enabled: true, tips_enabled: true, pay_first_enabled: false });
  });
});
