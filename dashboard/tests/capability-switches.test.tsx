// The console offers a capability switch only where a release reads it (ADR-0160 decision 5).
//
// `GET /admin/capabilities` marks `tabs_enabled`, `pay_first_enabled`, `barcode_enabled` and
// `queue_number_enabled` as not offered: no tab, pay-first flow or barcode screen exists, and every
// tableless order is given a queue number whatever the switch says, so turning one on changed
// nothing at any store. These pin what the capability form does with that, drawn by the Settings
// area's Features group (Configuration's direct-publish card went in step 4.9, ADR-0342):
//
//   * it draws no switch for a flag the catalogue does not offer, and neither a preset nor a save
//     sets one, so a store's stored value stays as it is;
//   * a store that has one on is told so in one muted line;
//   * the one exception: table service excludes pay-first, so a save that leaves tables on for a
//     store whose stored pay-first is on turns pay-first off too, and the line says so;
//   * a preset that turns on none of the offered switches, Retail, is not offered;
//   * every other switch draws and saves as before, and a cloud older than the field has every
//     flag and preset offered, as it always had.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Config } from "../src/screens/Config";
import { CapabilitiesEditor } from "../src/screens/settings-area/CapabilitiesEditor";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza Vietnam" };
const STORE = { id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Ginza" };

const FLAGS = [
  { key: "tables_enabled", default_on: true, description: "Table service", offered: true },
  { key: "tabs_enabled", default_on: false, description: "Tabs", offered: false },
  { key: "pay_first_enabled", default_on: false, description: "Pay first", offered: false },
  { key: "barcode_enabled", default_on: false, description: "Barcode entry", offered: false },
  { key: "queue_number_enabled", default_on: false, description: "Queue numbers", offered: false },
  { key: "tips_enabled", default_on: true, description: "Tips", offered: true },
];

const CATALOGUE = {
  flags: FLAGS,
  presets: [
    { id: "full_service", keys: ["tables_enabled", "tips_enabled"] },
    { id: "counter", keys: ["pay_first_enabled", "queue_number_enabled", "tips_enabled"] },
    { id: "retail", keys: ["barcode_enabled"] },
  ],
  rules: [
    {
      id: "pay_first.excludes.tables",
      description: "pay_first_enabled cannot be on with tables_enabled",
    },
  ],
};

const HIDDEN = ["tabs_enabled", "pay_first_enabled", "barcode_enabled", "queue_number_enabled"];

/** Each switch by the name the console gives it (UX Phase 1): an owner reads words, not keys. */
const NAME: Record<string, string> = {
  tables_enabled: "Table service",
  tabs_enabled: "Tabs",
  pay_first_enabled: "Pay before cooking",
  barcode_enabled: "Barcode scanning",
  queue_number_enabled: "Queue numbers",
  tips_enabled: "Tips",
};
const named = (key: string) => NAME[key] ?? key;

const capabilityCatalogue = vi.fn();
const effectiveConfig = vi.fn();
const saveNodeDraft = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    configNodes: () => Promise.resolve({ current_version_id: null, nodes: [] }),
    configVersions: () => Promise.resolve([]),
    capabilityCatalogue: () => capabilityCatalogue(),
  },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  listConfigDrafts: () => Promise.resolve([]),
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
}));

/** Mounts the Features editor over a store whose effective document is `document`. */
async function mount(document: Record<string, boolean>) {
  effectiveConfig.mockResolvedValue(document);
  render(() => <CapabilitiesEditor drafts={[]} onSaved={() => undefined} />);
  return (await screen.findByRole("checkbox", { name: named("tables_enabled") })) as HTMLInputElement;
}

/** What the last capability draft saved. */
async function published(): Promise<Record<string, boolean>> {
  await waitFor(() => expect(saveNodeDraft).toHaveBeenCalled());
  const calls = saveNodeDraft.mock.calls;
  const [, , node, body] = calls[calls.length - 1] as [string, string, string, { flags: Record<string, boolean> }];
  expect(node).toBe("capabilities");
  return body.flags;
}

describe("the capability switches the console offers", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    capabilityCatalogue.mockResolvedValue(CATALOGUE);
    saveNodeDraft.mockResolvedValue({});
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  it("draws no switch for a flag no release reads", async () => {
    await mount({});
    expect(screen.getByRole("checkbox", { name: named("tips_enabled") })).toBeTruthy();
    for (const hidden of HIDDEN) {
      expect(screen.queryByRole("checkbox", { name: named(hidden) })).toBeNull();
      expect(screen.queryByText(hidden)).toBeNull();
      expect(screen.queryByText(named(hidden))).toBeNull();
    }
    expect(screen.queryByText(/set but not used/)).toBeNull();
  });

  it("tells a store that has one on in one muted line, and no preset or save sets it", async () => {
    await mount({ tables_enabled: false, pay_first_enabled: true, queue_number_enabled: true });
    const lines = screen.getAllByText(/set but not used by this release/);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.textContent).toBe(
      "Pay before cooking, Queue numbers: set but not used by this release.",
    );
    expect(screen.queryByRole("checkbox", { name: named("pay_first_enabled") })).toBeNull();

    // The counter preset names pay-first and a queue number: the form sets the switch it offers.
    fireEvent.click(screen.getByRole("button", { name: "Counter" }));
    fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
    expect(await published()).toEqual({ tables_enabled: false, tips_enabled: true });
  });

  it("turns a stored pay-first off when table service goes on, says so, and is accepted", async () => {
    const tables = await mount({ tables_enabled: false, pay_first_enabled: true });
    expect(
      screen.getByText("Pay before cooking: set but not used by this release."),
    ).toBeTruthy();

    fireEvent.click(tables);
    expect(
      screen.getByText("Pay before cooking will be turned off because table service excludes it."),
    ).toBeTruthy();
    expect(screen.queryByText(/set but not used/)).toBeNull();
    expect(screen.queryByText(/Resolve these conflicts/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
    expect(await published()).toEqual({
      tables_enabled: true,
      tips_enabled: true,
      pay_first_enabled: false,
    });
    expect((await screen.findAllByText("Draft saved for Ginza. Apply it when you are ready.")).length).toBe(1);

    // And through the preset that always cleared it: Full service.
    cleanup();
    saveNodeDraft.mockClear();
    await mount({ tables_enabled: false, pay_first_enabled: true });
    fireEvent.click(screen.getByRole("button", { name: "Full service" }));
    fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
    expect(await published()).toEqual({
      tables_enabled: true,
      tips_enabled: true,
      pay_first_enabled: false,
    });
  });

  it("leaves a stored pay-first unwritten while table service stays off", async () => {
    await mount({ tables_enabled: false, pay_first_enabled: true });
    fireEvent.click(screen.getByRole("checkbox", { name: named("tips_enabled") }));
    fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
    expect(await published()).toEqual({ tables_enabled: false, tips_enabled: false });
  });

  it("does not offer a preset that turns on none of the offered switches", async () => {
    await mount({});
    expect(screen.getByRole("button", { name: "Full service" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Counter" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retail" })).toBeNull();
  });

  it("draws and saves every other switch as before", async () => {
    const tables = await mount({ tables_enabled: true });
    expect(tables.checked).toBe(true);
    fireEvent.click(tables);
    fireEvent.click(screen.getByRole("checkbox", { name: named("tips_enabled") }));
    fireEvent.click(screen.getByRole("button", { name: "Save draft" }));
    expect(await published()).toEqual({ tables_enabled: false, tips_enabled: false });
  });

  it("offers every flag and preset where the cloud is older than the field", async () => {
    capabilityCatalogue.mockResolvedValue({
      ...CATALOGUE,
      flags: FLAGS.map(({ key, default_on, description }) => ({ key, default_on, description })),
    });
    await mount({});
    for (const flag of HIDDEN) {
      expect(screen.getByRole("checkbox", { name: named(flag) })).toBeTruthy();
    }
    expect(screen.getByRole("button", { name: "Retail" })).toBeTruthy();
  });
});

describe("the words the capability form and the Configuration screen use", () => {
  // ux-hq #5, ux-global #10: the switches read `tables_enabled` and an English sentence in the
  // Vietnamese console, and the whole effective tree sat open as raw JSON.
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    capabilityCatalogue.mockResolvedValue(CATALOGUE);
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  it("names each switch and says what it does in words, never by its key", async () => {
    await mount({});
    expect(screen.queryByText("tables_enabled")).toBeNull();
    expect(screen.getByText("A floor plan, one open order per table, payment after the meal.")).toBeTruthy();
  });

  it("names a broken rule in words", async () => {
    // A catalogue that offers pay-first, so the rule can be broken by hand over table service.
    capabilityCatalogue.mockResolvedValue({
      ...CATALOGUE,
      flags: FLAGS.map((flag) => ({ ...flag, offered: true })),
    });
    await mount({ tables_enabled: true });
    fireEvent.click(screen.getByRole("checkbox", { name: named("pay_first_enabled") }));
    expect(
      await screen.findByText(
        "Pay before cooking cannot be on with table service: they are opposite ways of serving.",
      ),
    ).toBeTruthy();
  });

  it("folds the raw effective tree under Technical details", async () => {
    effectiveConfig.mockResolvedValue({ tables_enabled: true });
    render(() => <Config />);
    const folded = await screen.findByTestId("effective-json");
    expect(folded.tagName).toBe("DETAILS");
    expect((folded as HTMLDetailsElement).open).toBe(false);
  });
});

