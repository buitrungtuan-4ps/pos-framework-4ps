// The publish centre, and the two things it must never soften
// ([ADR-0125](../../docs/adr/0125-a-release-is-one-decision-many-writes.md)).
//
// A release is one decision and many writes, and both halves can go wrong on this screen in a way
// that looks fine:
//
//   * **The report must show every pair, and a failed pair must carry its reason.** A release that
//     could only read "done" or "failed" would be useless at forty stores: what an operator needs at
//     04:05 on Monday is the two shops that did not take it. A pair that failed is still `pending` —
//     the activator retries it — so the screen has to show the reason beside a neutral badge rather
//     than drawing a retry as a loss.
//   * **The two moments must stay two.** "Monday 04:00, local" and "one instant in UTC" are
//     different questions, and a screen that sent both would be asking the server for a refusal. A
//     store with no published timezone can only take the second, which is why the first exists as a
//     separate field rather than as a checkbox on the same one.
//
// Also pinned: `partial` is drawn as danger. `applied` is the only unqualified good, and a release
// that shipped to thirty-eight of forty shops is not one of them.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Releases } from "../src/screens/Releases";
import { selectTenant } from "../src/state/session";
import en from "../src/i18n/en.json";

const messages = en as Record<string, string>;

const TENANT = { tenant_id: "01M22190WCY5PS7KCA7ET7H679", name: "Demo Pizza Vietnam" };

const STORES = [
  { store_id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Bến Thành", brand_id: null, status: "active", etag: "v1" },
  { store_id: "01STOREBBBBBBBBBBBBBBBBBBB", name: "Ginza", brand_id: null, status: "active", etag: "v1" },
];

const GROUP = {
  group_id: "01GROUPAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.tenant_id,
  name: "Tết cohort",
  status: "active",
  store_ids: STORES.map((store) => store.store_id),
  etag: "g1",
};

const RELEASE = {
  release_id: "01RELEASEAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.tenant_id,
  name: "Tết 2027",
  status: "partial",
  target_group_id: GROUP.group_id,
  wall_clock_date: "2027-02-08",
  wall_clock_time: "04:00",
  instant_at_ms: null,
  created_by: "01ADMINAAAAAAAAAAAAAAAAAAA",
  created_at_ms: 1_700_000_000_000,
  updated_at_ms: 1_700_000_100_000,
};

/** A second release, still a draft — the only state from which one can be scheduled. */
const DRAFT = {
  ...RELEASE,
  release_id: "01RELEASEBBBBBBBBBBBBBBBBB",
  name: "Opening day",
  status: "draft",
  // No cohort, so the two rows stay tellable apart and the schedule form shows the store picker —
  // the other half of ADR-0125 §3's "the store list is taken at schedule time".
  target_group_id: null,
  wall_clock_date: null,
  wall_clock_time: null,
};

/**
 * One release's pairs, in the three states the grid must tell apart — and the one that is easiest
 * to get wrong: a pair that is still `pending` *and* carries the reason it last could not apply.
 */
const REPORT = {
  release: RELEASE,
  pairs: [
    {
      pair_id: "01PAIRAAAAAAAAAAAAAAAAAAAA",
      store_id: STORES[0]!.store_id,
      node: "menu",
      status: "applied",
      effective_at_ms: 1_800_000_000_000,
      applied_version_id: "01VERSIONAAAAAAAAAAAAAAAAA",
      failure: null,
    },
    {
      pair_id: "01PAIRBBBBBBBBBBBBBBBBBBBB",
      store_id: STORES[1]!.store_id,
      node: "menu",
      status: "pending",
      effective_at_ms: 1_800_000_007_200,
      applied_version_id: null,
      failure: "the menu names an archived item",
    },
  ],
};

const MENU = {
  menu_id: "01MENUAAAAAAAAAAAAAAAAAAAA",
  tenant_id: TENANT.tenant_id,
  name: "Standard",
  parent_menu_id: null,
  status: "active",
  etag: "m1",
};

const createRelease = vi.fn();
const scheduleRelease = vi.fn();
const readRelease = vi.fn();
const cancelRelease = vi.fn();
const readChannels = vi.fn();
const capabilityCatalogue = vi.fn();
const effectiveConfig = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listReleases: () => Promise.resolve([RELEASE, DRAFT]),
    listStoreGroups: () => Promise.resolve([GROUP]),
    listStores: () => Promise.resolve(STORES),
    listMenus: () => Promise.resolve([MENU]),
    capabilityCatalogue: () => capabilityCatalogue(),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    readChannels: (...args: unknown[]) => readChannels(...args),
    readRelease: (...args: unknown[]) => readRelease(...args),
    createRelease: (...args: unknown[]) => createRelease(...args),
    scheduleRelease: (...args: unknown[]) => scheduleRelease(...args),
    cancelRelease: (...args: unknown[]) => cancelRelease(...args),
  },
  ApiError: class ApiError extends Error {},
}));

/**
 * Mounts the screen at `url` and waits for the one release to arrive.
 *
 * Inside a `MemoryRouter` because the screen reads `?node=` — a publish bar hands it the node it came
 * from (L1), and that is a router primitive, not a `window.location` read, so that it re-reads on a
 * client-side navigation rather than only on a full load.
 */
async function mount(url = "/t/tenant/releases") {
  const history = createMemoryHistory();
  history.set({ value: url });
  render(() => (
    <MemoryRouter history={history}>
      <Route path="/t/:tenant/releases" component={Releases} />
    </MemoryRouter>
  ));
  await waitFor(() => expect(screen.getByText(RELEASE.name)).toBeTruthy());
}

describe("the publish centre", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    readRelease.mockResolvedValue(REPORT);
    capabilityCatalogue.mockResolvedValue({ flags: [], presets: [], rules: [] });
    createRelease.mockResolvedValue({ ...DRAFT, name: "Menu tháng 3", target_group_id: GROUP.group_id });
    scheduleRelease.mockResolvedValue(REPORT);
    selectTenant(TENANT.tenant_id, TENANT.name);
  });
  afterEach(cleanup);

  it("shows a release aimed at a cohort, at the moment the operator said", async () => {
    await mount();

    // Not an instant: the operator said "04:00, local", and forty shops will each reach that hour
    // at their own moment. Printing one converted timestamp here would be the screen deciding which
    // shop's clock is the real one.
    expect(screen.getByText(/2027-02-08.*04:00/)).toBeTruthy();
    expect(screen.getByText(new RegExp(GROUP.name))).toBeTruthy();
  });

  it("draws a partly-done release as a failure, not as done", async () => {
    await mount();

    // `applied` is the only unqualified good. A release that reached thirty-eight of forty shops is
    // the case `partial` exists for, and the badge must not read like a success.
    const badge = screen.getByText(messages["releases.status.partial"]!);
    expect(badge.className).toContain("danger");
  });

  it("reports every pair, and a pair that could not apply carries why", async () => {
    await mount();
    // Two releases, so two Report buttons. The first row is the one the fixture reports on.
    fireEvent.click(screen.getAllByRole("button", { name: messages["releases.viewReport"]! })[0]!);

    await waitFor(() =>
      expect(screen.getByText("the menu names an archived item")).toBeTruthy(),
    );
    // Both shops, named — the grid is the deliverable, not the button.
    expect(screen.getByText(STORES[0]!.name)).toBeTruthy();
    expect(screen.getByText(STORES[1]!.name)).toBeTruthy();
    // The failed pair is still waiting, because the activator retries it. Drawing it as lost would
    // send an operator to fix by hand what the next tick is about to do.
    expect(screen.getByText(messages["releases.pair.pending"]!)).toBeTruthy();
  });

  it("asks before it cancels a release, says a refusal in the question, and sends one cancel", async () => {
    // One click cancelled every store still waiting, and nothing brings a cancelled release back.
    await mount();
    const start = screen.getByRole("button", { name: messages["releases.cancel"]! });
    fireEvent.click(start);
    const dialog = await screen.findByRole("dialog", { name: "Cancel Opening day?" });
    expect(cancelRelease).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByRole("button", { name: messages["releases.keep"]! }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(cancelRelease).not.toHaveBeenCalled();

    cancelRelease.mockRejectedValueOnce(new Error("The release has already started"));
    fireEvent.click(start);
    const again = await screen.findByRole("dialog");
    const confirm = within(again).getByRole("button", { name: messages["releases.cancel"]! }) as HTMLButtonElement;
    fireEvent.click(confirm);
    expect(confirm.disabled).toBe(true);
    await within(again).findByText(/already started/);

    cancelRelease.mockResolvedValueOnce({ ...REPORT, release: { ...DRAFT, status: "cancelled" } });
    fireEvent.click(confirm);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(cancelRelease).toHaveBeenCalledTimes(2);
    expect(cancelRelease).toHaveBeenLastCalledWith(TENANT.tenant_id, DRAFT.release_id);
  });

  it("carries the node a publish bar handed it into the schedule it opens", async () => {
    // The point of L1: an operator who has assembled nine nodes should not have to remember to press
    // nine buttons on Monday morning. Arriving from Tax rates, the node is already chosen — and it is
    // chosen at *schedule* time, which is when it is snapshotted, not invented into a draft here.
    await mount("/t/tenant/releases?node=tax");
    expect(screen.getByText(/Tax rates is ready to go into a release/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: messages["releases.schedule"]! }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: messages["releases.scheduleNow"]! })).toBeTruthy(),
    );
    // Shown as a chosen toggle, not merely remembered in a signal.
    expect(
      screen.getByRole("checkbox", { name: messages["storeGroups.node.tax"]! }).getAttribute(
        "aria-checked",
      ),
    ).toBe("true");
  });

  it("ignores a node it does not recognise rather than offering it", async () => {
    // `?node=` arrives from a link, and a link can be edited or can go stale across a release of the
    // console. An unknown key is dropped: pre-ticking something the schedule cannot carry would send
    // the operator to a refusal they did not cause.
    await mount("/t/tenant/releases?node=locale");
    expect(screen.queryByText(/is ready to go into a release/)).toBeNull();
  });

  it("sends one moment only: the one the operator chose", async () => {
    await mount();
    fireEvent.click(screen.getByRole("button", { name: messages["releases.new"]! }));

    // The hint sits inside the `<label>`, so a field's accessible name is its label *followed by*
    // its hint. Anchored at the start rather than matched exactly, which is what the markup gives.
    const type = (label: string, value: string) => {
      const field = screen.getByLabelText(new RegExp(`^${label}`)) as HTMLInputElement;
      fireEvent.input(field, { target: { value } });
    };
    type(messages["releases.name"]!, "Tết 2028");
    // "Monday 04:00, local" and "one instant" are two questions; the panel asks one at a time, so
    // a date typed and then left behind for an instant is never sent beside it.
    fireEvent.click(screen.getByRole("radio", { name: messages["releases.whenLocal"]! }));
    type(messages["releases.wallDate"]!, "2028-02-08");
    fireEvent.click(screen.getByRole("radio", { name: messages["releases.whenInstant"]! }));
    type(messages["releases.instant"]!, "2028-02-08T04:00");
    fireEvent.click(screen.getByRole("button", { name: messages["releases.saveDraft"]! }));

    await waitFor(() => expect(createRelease).toHaveBeenCalledTimes(1));
    const moment = createRelease.mock.calls[0]?.[2] as Record<string, unknown>;
    expect(moment.instantAtMs).toBe(new Date("2028-02-08T04:00").getTime());
    expect(moment.wallClockDate).toBeUndefined();
    expect(scheduleRelease).not.toHaveBeenCalled();
  });
});

/** Chooses `label` in the single picker whose accessible name is `field`. */
function choose(field: string, label: string) {
  fireEvent.click(screen.getByRole("button", { name: (name) => name.startsWith(`${field} `) }));
  fireEvent.click(screen.getByRole("option", { name: label }));
}

/** Opens a new release with a name, aimed at the one group. */
async function newReleaseForTheGroup() {
  await mount();
  fireEvent.click(screen.getByRole("button", { name: messages["releases.new"]! }));
  const name = screen.getByLabelText(new RegExp(`^${messages["releases.name"]!}`));
  fireEvent.input(name, { target: { value: "Menu tháng 3" } });
  choose(messages["releases.targetGroup"]!, GROUP.name);
}

// UX Phase 5 (ux-hq #9): Đợt phát hành is the one way to push to many stores, so what the Store
// groups screen's batch publish promised is pinned here now.
describe("a release to a group or a list of stores", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    readRelease.mockResolvedValue(REPORT);
    capabilityCatalogue.mockResolvedValue({ flags: [], presets: [], rules: [] });
    createRelease.mockResolvedValue({ ...DRAFT, name: "Menu tháng 3", target_group_id: GROUP.group_id });
    scheduleRelease.mockResolvedValue(REPORT);
    selectTenant(TENANT.tenant_id, TENANT.name);
  });
  afterEach(cleanup);

  it("schedules a menu for a group now, in one panel, and shows the per-shop report", async () => {
    await newReleaseForTheGroup();
    fireEvent.click(screen.getByRole("checkbox", { name: messages["storeGroups.node.menu"]! }));
    choose(messages["releases.menu"]!, MENU.name);
    fireEvent.click(screen.getByRole("button", { name: messages["releases.scheduleNow"]! }));

    await waitFor(() => expect(scheduleRelease).toHaveBeenCalledTimes(1));
    const moment = createRelease.mock.calls[0]?.[2] as Record<string, unknown>;
    expect(moment.targetGroupId).toBe(GROUP.group_id);
    expect(typeof moment.instantAtMs).toBe("number");
    expect(scheduleRelease).toHaveBeenCalledWith(
      TENANT.tenant_id,
      DRAFT.release_id,
      [{ node: "menu", arguments: { menu_id: MENU.menu_id } }],
      undefined,
    );
    // Every shop is named, including the one still waiting with its reason.
    await waitFor(() => expect(screen.getByText("the menu names an archived item")).toBeTruthy());
  });

  it("offers the twelve nodes a release can carry, and none that is per store", async () => {
    await mount();
    fireEvent.click(screen.getByRole("button", { name: messages["releases.new"]! }));
    const offered = screen.getAllByRole("checkbox").map((node) => node.textContent);
    expect(offered).toHaveLength(12);
    expect(offered).not.toContain(messages["settings.area.group.retention"]);
    expect(offered).not.toContain(messages["nav.config"]);
  });

  it("refuses a copied setting before writing anything when the source has nothing to copy", async () => {
    readChannels.mockResolvedValue(null);
    await newReleaseForTheGroup();
    fireEvent.click(screen.getByRole("checkbox", { name: messages["storeGroups.node.channels"]! }));
    choose(messages["storeGroups.copyFrom"]!, STORES[0]!.name);
    fireEvent.click(screen.getByRole("button", { name: messages["releases.scheduleNow"]! }));

    await waitFor(() =>
      expect(screen.getByText(messages["storeGroups.sourceHasNoNode"]!)).toBeTruthy(),
    );
    // Read first, so no draft was written and no shop was sent an empty document.
    expect(createRelease).not.toHaveBeenCalled();
    expect(scheduleRelease).not.toHaveBeenCalled();
  });

  it("carries pay-first off with a capability copy that turns table service on", async () => {
    capabilityCatalogue.mockResolvedValue({
      flags: [
        { key: "tables_enabled", default_on: true, description: "Tables", offered: true },
        { key: "pay_first_enabled", default_on: false, description: "Pay first", offered: false },
        { key: "tips_enabled", default_on: true, description: "Tips", offered: true },
      ],
      presets: [],
      rules: [],
    });
    effectiveConfig.mockResolvedValue({ tables_enabled: true, tips_enabled: true });
    await newReleaseForTheGroup();
    fireEvent.click(
      screen.getByRole("checkbox", { name: messages["storeGroups.node.capabilities"]! }),
    );
    choose(messages["storeGroups.copyFrom"]!, STORES[0]!.name);
    fireEvent.click(screen.getByRole("button", { name: messages["releases.scheduleNow"]! }));

    await waitFor(() => expect(scheduleRelease).toHaveBeenCalledTimes(1));
    expect(scheduleRelease.mock.calls[0]?.[2]).toEqual([
      {
        node: "capabilities",
        arguments: { flags: { tables_enabled: true, tips_enabled: true, pay_first_enabled: false } },
      },
    ]);
  });

  it("opens a new release aimed at the group Store groups linked from", async () => {
    await mount(`/t/tenant/releases?group=${GROUP.group_id}`);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: messages["releases.scheduleNow"]! })).toBeTruthy(),
    );
    expect(screen.getAllByText(GROUP.name).length).toBeGreaterThan(0);
  });
});
