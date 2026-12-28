// What is left of the Channels & payments screen since step 4.9: the allowed origins, primed from a
// read of its own, under the title "Allowed origins", and a link to each Settings group its other
// cards moved to (QR ordering's switch went to the QR ordering group). Pinned here:
//
//   * the screen names the three groups and links each one for the store in context, where the
//     channels and payment methods, QR ordering and delivery app policies are edited now;
//   * it no longer offers QR ordering's switch;
//   * a read that fails takes the card down in plain words, and it will not publish.
//
// What the moved cards pinned (a vendors node in the integrations shape, a failed read that keeps a
// form shut) is pinned on their Settings editors (`vendors-editor.test.tsx`, `qr-editor.test.tsx`,
// `channels-tender-editor.test.tsx`).

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Channels } from "../src/screens/Channels";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Fake Tenant" };
const STORE = { id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Fake Store" };

const readOrigins = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    readOrigins: (...args: unknown[]) => readOrigins(...args),
    configNodes: () => Promise.resolve({ current_version_id: null, nodes: [] }),
  },
  ApiError: class ApiError extends Error {},
}));

async function mount() {
  render(() => <Channels />);
  await waitFor(() => expect(readOrigins).toHaveBeenCalled());
  await screen.findByRole("heading", { level: 1, name: "Allowed origins" });
}

describe("the Allowed origins screen (once Channels & payments)", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    readOrigins.mockResolvedValue({ allowed: ["https://app.example.test"] });
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  it("links each group its moved cards are edited in now", async () => {
    await mount();
    const links = ["channels", "qr", "vendors", "origins"].map(
      (group) => document.querySelector(`[data-moved-to-settings="${group}"] a`) as HTMLAnchorElement | null,
    );
    expect(links.map((link) => link?.textContent)).toEqual([
      "Sales channels and payment methods",
      "QR ordering",
      "Delivery app policies",
      "Allowed origins",
    ]);
    expect(links[1]?.getAttribute("href")).toBe(`/t/${TENANT.id}/settings?store=${STORE.id}&node=qr`);
    expect(screen.queryByRole("button", { name: "Publish channels" })).toBeNull();
    expect(screen.queryByLabelText("Takeaway")).toBeNull();
    expect(screen.queryByRole("switch", { name: "QR ordering" })).toBeNull();
  });

  it("takes the card down when its read failed, in plain words", async () => {
    readOrigins.mockRejectedValue(new Error("network down"));
    await mount();
    await waitFor(() => expect(screen.getAllByText(/could not be read for this store/).length).toBe(1));
    expect(screen.queryByText(/network down/)).toBeNull();
    expect(screen.getByRole("button", { name: "Publish origins" })).toHaveProperty("disabled", true);
  });
});
