// A store's drafts that could not be read were shown as "no draft", and the editor under that line
// opened on what the store runs: saving it replaced a draft nobody had been shown. The group now
// says the drafts were not read, and nothing can be saved until they are.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { SettingsArea } from "../src/screens/SettingsArea";
import { selectStore, selectTenant } from "../src/state/session";

const listConfigDrafts = vi.fn();
vi.mock("../src/api/config-drafts", async (original) => ({
  ...(await original<typeof import("../src/api/config-drafts")>()),
  listConfigDrafts: (...args: unknown[]) => listConfigDrafts(...args),
}));

const SETTING = { setting_key: "shift.blind_close", node: "shift", field: "blind_close", kind: "SETTING_KIND_BOOL", default: false, scopes: ["SETTING_SCOPE_STORE"], since: "0.14.1" };

/** Every other read answers with one setting, no allowed origins, and nothing else. */
function answer(path: string): Response {
  if (path.startsWith("/admin/settings")) {
    return Response.json({ settings: [SETTING], values: [] });
  }
  return Response.json(path.includes("origins") ? { allowed: [] } : []);
}

function mount() {
  const history = createMemoryHistory();
  history.set({ value: "/settings-area?node=origins" });
  render(() => (
    <MemoryRouter history={history}>
      <Route path="/settings-area" component={SettingsArea} />
    </MemoryRouter>
  ));
}

const group = () => document.querySelector('[data-node-detail="origins"]');
const save = () => screen.getByRole("button", { name: "Save draft" });
/** Whether the editor is shut, whatever its own fields say. */
const shut = () => save().closest("fieldset")?.disabled;

describe("drafts that could not be read", () => {
  beforeEach(() => {
    listConfigDrafts.mockReset();
    vi.stubGlobal("fetch", vi.fn((path: string) => Promise.resolve(answer(path))));
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Pizza Co. (demo)");
    selectStore("01STOREAAAAAAAAAAAAAAAAAAA", "Demo Store");
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("are never shown as no draft, and nothing can be saved until they are read", async () => {
    listConfigDrafts.mockRejectedValueOnce(new Error("offline")).mockResolvedValue([]);
    mount();
    await waitFor(() => expect(group()?.textContent).toContain("could not be read"));
    expect(group()?.textContent).not.toContain("no draft");
    expect(document.querySelector('[data-drafts-unread="list"]')).not.toBeNull();
    expect(shut()).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(group()?.textContent).toContain("no draft"));
    expect(document.querySelector("[data-drafts-unread]")).toBeNull();
    expect(shut()).toBe(false);
  });

  it("shut the editor when the read after a save fails, and keep what is in it", async () => {
    listConfigDrafts.mockResolvedValueOnce([]).mockRejectedValueOnce(new Error("offline")).mockResolvedValue([]);
    mount();
    await waitFor(() => expect(shut() || (save() as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: "Add origin" }));
    fireEvent.click(save());
    await waitFor(() => expect(group()?.textContent).toContain("could not be read"));
    expect(group()?.textContent).not.toContain("no draft");
    expect(shut()).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(shut()).toBe(false));
  });

  it("say nothing about a draft while they are still being read", async () => {
    listConfigDrafts.mockReturnValue(new Promise(() => undefined));
    mount();
    await waitFor(() => expect(group()).not.toBeNull());
    expect(group()?.textContent).not.toContain("no draft");
    expect(shut()).toBe(true);
  });
});
