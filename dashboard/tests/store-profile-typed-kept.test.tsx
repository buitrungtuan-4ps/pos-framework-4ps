// The Settings area's "Store profile and language" group (step 4.3; ADR-0331 decision 8) is seeded
// from two reads that land when they land: what the store runs, and the store's drafts. The drafts
// read used to remount the whole form each time it landed, and the form re-hydrated on every read,
// so a drafts read arriving after someone had typed threw the typed value away and Save draft sent
// the old one (the console replay saved `store_profile.legal_name: ""` after a name was typed).
// Pinned here, through the group page rather than the form alone, because the remount was the page's:
//
//   * the profile fields wait for what the store runs, so nobody types over values about to land;
//   * a drafts read landing after someone typed keeps what they typed, and Save draft sends it;
//   * a form nobody has touched still follows a draft that lands.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { NODE_GROUPS } from "../src/lib/node-groups";
import { NodeGroupDetail } from "../src/screens/settings-area/NodeGroup";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

/** What the store runs. Fake values only. */
const RUNS = { locale: { country_code: "VN", currency_code: "VND" }, store_profile: { legal_name: "Runs Pizza Co. (fake)" } };

const saveNodeDraft = vi.fn();
const effectiveConfig = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listAdmins: () => Promise.resolve([]),
    listCountries: () => Promise.resolve([]),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    configNodes: () => Promise.resolve({ current_version_id: null, nodes: [] }),
  },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/config-drafts", () => ({
  saveNodeDraft: (...args: unknown[]) => saveNodeDraft(...args),
  discardConfigDraft: vi.fn(),
  previewDraft: vi.fn(),
  publishConfigDraft: vi.fn(),
}));

const STORE_GROUP = NODE_GROUPS.find((group) => group.id === "store")!;

function legalName(): HTMLInputElement {
  return screen.getByLabelText(/^Registered name/) as HTMLInputElement;
}

/** The form has opened on what the store runs. */
async function opened() {
  await waitFor(() => expect(legalName().value).toBe("Runs Pizza Co. (fake)"));
}

/** Every pending read and effect has run. */
async function settled() {
  await new Promise((resolve) => setTimeout(resolve, 20));
}

function profileDraft(legal_name: string): ConfigDraft {
  return { node: "store_profile", body: { legal_name } } as unknown as ConfigDraft;
}

describe("the store profile group", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    saveNodeDraft.mockResolvedValue({});
    effectiveConfig.mockResolvedValue({ ...RUNS });
    selectTenant(TENANT, "Demo Pizza Vietnam");
    selectStore(STORE, "Ginza");
  });
  afterEach(cleanup);

  it("shows the profile fields only once what the store runs has landed", async () => {
    let land: (value: unknown) => void = () => undefined;
    effectiveConfig.mockReturnValue(new Promise((resolve) => (land = resolve)));
    render(() => <NodeGroupDetail group={STORE_GROUP} drafts={[]} onChanged={() => undefined} backHref={undefined} />);
    await waitFor(() => expect(effectiveConfig).toHaveBeenCalled());
    expect(screen.queryByLabelText(/^Registered name/)).toBeNull();
    land({ ...RUNS });
    await waitFor(() => expect(legalName().value).toBe("Runs Pizza Co. (fake)"));
  });

  it("keeps a typed legal name when the drafts read lands after it, and saves it", async () => {
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[] | null>(null);
    render(() => <NodeGroupDetail group={STORE_GROUP} drafts={drafts()} onChanged={() => undefined} backHref={undefined} />);
    await opened();
    fireEvent.input(legalName(), { target: { value: "Replay Pizza Co. (fake)" } });

    setDrafts([]);
    await settled();
    expect(legalName().value).toBe("Replay Pizza Co. (fake)");

    const saves = screen.getAllByRole("button", { name: /^Save draft$/ });
    fireEvent.click(saves[saves.length - 1]!);
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalled());
    expect(saveNodeDraft).toHaveBeenCalledWith(
      TENANT,
      STORE,
      "store_profile",
      expect.objectContaining({ legal_name: "Replay Pizza Co. (fake)" }),
    );
  });

  it("keeps a typed legal name when a re-read brings another node's draft", async () => {
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[] | null>([]);
    render(() => <NodeGroupDetail group={STORE_GROUP} drafts={drafts()} onChanged={() => undefined} backHref={undefined} />);
    await opened();
    fireEvent.input(legalName(), { target: { value: "Replay Pizza Co. (fake)" } });
    setDrafts([{ node: "locale", body: { country_code: "VN", currency_code: "VND" } } as unknown as ConfigDraft]);
    await settled();
    expect(legalName().value).toBe("Replay Pizza Co. (fake)");
  });

  it("keeps what is typed in one card when the other card is saved", async () => {
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[] | null>([]);
    render(() => <NodeGroupDetail group={STORE_GROUP} drafts={drafts()} onChanged={() => undefined} backHref={undefined} />);
    await opened();
    const cutoff = screen.getByLabelText(/^Business-date cutoff hour/) as HTMLInputElement;
    fireEvent.input(cutoff, { target: { value: "6" } });
    fireEvent.input(legalName(), { target: { value: "Replay Pizza Co. (fake)" } });
    const saves = screen.getAllByRole("button", { name: /^Save draft$/ });
    fireEvent.click(saves[saves.length - 1]!);
    await waitFor(() => expect(saveNodeDraft).toHaveBeenCalled());
    await settled();
    // The save makes the area read its drafts again.
    setDrafts([profileDraft("Replay Pizza Co. (fake)")]);
    await settled();
    expect(cutoff.value).toBe("6");
    expect(legalName().value).toBe("Replay Pizza Co. (fake)");
  });

  it("follows a draft that lands while nobody has touched the form", async () => {
    const [drafts, setDrafts] = createSignal<readonly ConfigDraft[] | null>(null);
    render(() => <NodeGroupDetail group={STORE_GROUP} drafts={drafts()} onChanged={() => undefined} backHref={undefined} />);
    await opened();
    setDrafts([profileDraft("Drafted Pizza Co. (fake)")]);
    await waitFor(() => expect(legalName().value).toBe("Drafted Pizza Co. (fake)"));
  });
});
