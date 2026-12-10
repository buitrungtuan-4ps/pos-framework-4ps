// Store groups manage which stores are in a group (UX Phase 5, ux-hq #9). Pushing configuration to
// a group is done in one place, Đợt phát hành, so this screen offers no publish of its own: each
// group links there with the group chosen. What it still shows is the history of the batches it ran
// before, with the three outcomes kept apart — a shop that was deliberately protected (`skipped`) is
// never filed beside one that broke (`failed`), and each carries the refusal's own sentence.
//
// The publish's own properties (the node list, the copy read first, pay-first off with tables on)
// are pinned in `releases.test.tsx`, where the publish now is.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { StoreGroups } from "../src/screens/StoreGroups";
import { selectTenant } from "../src/state/session";
import en from "../src/i18n/en.json";

const messages = en as Record<string, string>;

const TENANT = { tenant_id: "01M22190WCY5PS7KCA7ET7H679", name: "Pizza 4P's Vietnam" };

const STORES = [
  { store_id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Bến Thành", brand_id: null, status: "active", etag: "v1" },
  { store_id: "01STOREBBBBBBBBBBBBBBBBBBB", name: "Xuân Thủy", brand_id: null, status: "active", etag: "v1" },
  { store_id: "01STORECCCCCCCCCCCCCCCCCCC", name: "Lê Thánh Tôn", brand_id: null, status: "active", etag: "v1" },
];

const GROUP = {
  group_id: "01GROUPAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.tenant_id,
  name: "Airport branches",
  status: "active",
  store_ids: STORES.map((store) => store.store_id),
  etag: "g1",
};

const MENU = {
  menu_id: "01MENUAAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.tenant_id,
  name: "Standard",
  parent_menu_id: null,
  status: "active",
  etag: "m1",
};

/** One batch over the three shops, in the three states ADR-0122 §6 distinguishes. */
const REPORT = {
  batch_id: "01BATCHAAAAAAAAAAAAAAAAAAA",
  group_id: GROUP.group_id,
  node: "menu",
  arguments: { menu_id: MENU.menu_id },
  actor_email: "ops@example.test",
  started_at_ms: 1_700_000_000_000,
  finished_at_ms: 1_700_000_001_000,
  applied: 1,
  skipped: 1,
  failed: 1,
  results: [
    {
      store_id: STORES[0]!.store_id,
      outcome: "applied",
      config_version_id: "01VERSIONAAAAAAAAAAAAAAAAA",
      at_ms: 1_700_000_000_100,
    },
    {
      store_id: STORES[1]!.store_id,
      outcome: "skipped",
      detail: "this store has no `tax` node yet; publish one to it before this",
      at_ms: 1_700_000_000_200,
    },
    {
      store_id: STORES[2]!.store_id,
      outcome: "failed",
      detail: "the menu names an archived item",
      at_ms: 1_700_000_000_300,
    },
  ],
};

const setStoreGroupMembers = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listStoreGroups: () => Promise.resolve([GROUP]),
    listStores: () => Promise.resolve(STORES),
    listStoreGroupBatches: () => Promise.resolve([REPORT]),
    setStoreGroupMembers: (...args: unknown[]) => setStoreGroupMembers(...args),
    createStoreGroup: vi.fn(),
    updateStoreGroup: vi.fn(),
  },
  ApiError: class ApiError extends Error {},
}));

/** Mounts the screen and waits for the one cohort to arrive. */
async function mount() {
  render(() => <StoreGroups />);
  await waitFor(() => expect(screen.getByText(GROUP.name)).toBeTruthy());
}

describe("store groups", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    selectTenant(TENANT.tenant_id, TENANT.name);
  });
  afterEach(cleanup);

  it("offers no publish of its own, and links each group to a release aimed at it", async () => {
    await mount();
    expect(screen.queryByRole("button", { name: /^(Publish|Áp dụng)$/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: messages["common.actions"]! }));
    const link = screen.getByRole("link", { name: messages["storeGroups.pushInRelease"]! });
    expect(link.getAttribute("href")).toContain(`/releases?group=${GROUP.group_id}`);
  });

  it("draws a protected shop differently from a broken one in the history, and quotes both", async () => {
    await mount();
    fireEvent.click(screen.getByRole("button", { name: messages["common.actions"]! }));
    fireEvent.click(screen.getByRole("button", { name: messages["storeGroups.history"]! }));

    await waitFor(() =>
      expect(screen.getAllByText(messages["storeGroups.outcome.skipped"]!).length).toBe(1),
    );
    expect(screen.getAllByText(messages["storeGroups.outcome.failed"]!).length).toBe(1);
    expect(screen.getAllByText(messages["storeGroups.outcome.applied"]!).length).toBe(1);
    expect(screen.getByText(REPORT.results[1]!.detail!)).toBeTruthy();
    expect(screen.getByText(REPORT.results[2]!.detail!)).toBeTruthy();
  });

  it("saves the whole membership under the version it was read at", async () => {
    setStoreGroupMembers.mockResolvedValue({ store_ids: [], etag: "g2" });
    await mount();
    // This row carries four verbs, so they live behind the kebab now (V19). The operator opens it
    // first, and so does this test rather than reaching past a menu a real one cannot skip.
    fireEvent.click(screen.getByRole("button", { name: messages["common.actions"]! }));
    fireEvent.click(screen.getByRole("button", { name: messages["storeGroups.editMembers"]! }));
    await waitFor(() => expect(screen.getByRole("dialog")).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: messages["action.save"]! }));

    await waitFor(() => expect(setStoreGroupMembers).toHaveBeenCalledTimes(1));
    expect(setStoreGroupMembers).toHaveBeenCalledWith(
      TENANT.tenant_id,
      GROUP.group_id,
      GROUP.store_ids,
      GROUP.etag,
    );
  });
});
