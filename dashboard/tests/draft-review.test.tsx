// A node's draft row in its Settings group (step 4.3; ADR-0331 decisions 4 and 5). Since step 4.9
// (ADR-0342) it reads what Apply would change as soon as it shows a draft, so turning a capability
// off is five clicks from the Features group and not six. Pinned here:
//
//   * the change is read when the row opens on a draft, and shown without a click;
//   * Apply is one click and says it applied, where the draft was;
//   * a stale draft applies only once its change has been read, and then accepts staleness;
//   * a read that fails says why and offers Review changes to try again;
//   * saving the draft again reads its change again.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ConfigDraft } from "../src/api/schemas";
import { DraftReview } from "../src/screens/settings-area/DraftReview";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const previewDraft = vi.fn();
const publishConfigDraft = vi.fn();

vi.mock("../src/api/config-drafts", () => ({
  previewDraft: (...args: unknown[]) => previewDraft(...args),
  publishConfigDraft: (...args: unknown[]) => publishConfigDraft(...args),
  discardConfigDraft: vi.fn(),
}));

function draft(saveTime: string, stale = false): ConfigDraft {
  return {
    node: "capabilities",
    body: { flags: { tips_enabled: false } },
    saved_by: "01ADMINAAAAAAAAAAAAAAAAAAA",
    save_time: saveTime,
    stale,
  } as unknown as ConfigDraft;
}

function mount(initial: ConfigDraft | undefined) {
  const [held, setHeld] = createSignal<ConfigDraft | undefined>(initial);
  const onChanged = vi.fn(() => setHeld(undefined));
  render(() => (
    <DraftReview tenant={TENANT} store={STORE} node="capabilities" draft={held()} admins={null} onChanged={onChanged} />
  ));
  return { setHeld, onChanged };
}

const apply = () => screen.getByRole("button", { name: "Apply" }) as HTMLButtonElement;

describe("a draft's row", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    previewDraft.mockResolvedValue({ unchanged: false, diff: { tips_enabled: false } });
    publishConfigDraft.mockResolvedValue({ config_version_id: "01VERSIONAAAAAAAAAAAAAAAAA" });
  });
  afterEach(cleanup);

  it("shows what Apply changes when it opens, with no click", async () => {
    mount(draft("2026-12-28T01:00:00Z"));
    expect(previewDraft).toHaveBeenCalledWith(TENANT, STORE, "capabilities");
    expect(await screen.findByText("tips_enabled: false")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Review changes" })).toBeNull();
  });

  it("applies in one click and says so where the draft was", async () => {
    const { onChanged } = mount(draft("2026-12-28T01:00:00Z"));
    await screen.findByText("tips_enabled: false");
    fireEvent.click(apply());
    await waitFor(() => expect(publishConfigDraft).toHaveBeenCalledWith(TENANT, STORE, "capabilities", false));
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
    const said = await waitFor(() => {
      const found = document.querySelector('[data-outcome="draft-applied"]');
      expect(found).not.toBeNull();
      return found;
    });
    expect(said?.textContent).toContain("applied");
  });

  it("holds a stale draft until its change is read, then accepts staleness", async () => {
    let land: (value: unknown) => void = () => undefined;
    previewDraft.mockReturnValue(new Promise((resolve) => (land = resolve)));
    mount(draft("2026-12-28T01:00:00Z", true));
    expect(apply().disabled).toBe(true);
    land({ unchanged: false, diff: { tips_enabled: false } });
    await waitFor(() => expect(apply().disabled).toBe(false));
    fireEvent.click(apply());
    await waitFor(() => expect(publishConfigDraft).toHaveBeenCalledWith(TENANT, STORE, "capabilities", true));
  });

  it("says why a read failed and offers to try again", async () => {
    previewDraft.mockRejectedValueOnce(new Error("offline"));
    mount(draft("2026-12-28T01:00:00Z"));
    const again = await screen.findByRole("button", { name: "Review changes" });
    fireEvent.click(again);
    expect(await screen.findByText("tips_enabled: false")).toBeTruthy();
    expect(previewDraft).toHaveBeenCalledTimes(2);
  });

  it("reads the change again when the draft is saved again, and not on a re-read that changes nothing", async () => {
    const { setHeld } = mount(draft("2026-12-28T01:00:00Z"));
    await screen.findByText("tips_enabled: false");
    setHeld(draft("2026-12-28T01:00:00Z"));
    await Promise.resolve();
    expect(previewDraft).toHaveBeenCalledTimes(1);
    previewDraft.mockResolvedValue({ unchanged: false, diff: { tips_enabled: true } });
    setHeld(draft("2026-12-28T02:00:00Z"));
    expect(await screen.findByText("tips_enabled: true")).toBeTruthy();
    expect(previewDraft).toHaveBeenCalledTimes(2);
  });
});
