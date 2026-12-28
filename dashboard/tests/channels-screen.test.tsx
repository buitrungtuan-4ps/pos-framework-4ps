// What is left of the Channels & payments screen since step 4.9: QR ordering's switch and the
// allowed origins, each primed from a read of its own, and a link to each Settings group its other
// four cards moved to. Pinned here:
//
//   * the screen names the three groups and links each one for the store in context, where the
//     channels and payment methods, QR ordering limits and delivery app policies are edited now;
//   * one read that fails takes only its own card down, in plain words, never the other.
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
const effectiveConfig = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    readOrigins: (...args: unknown[]) => readOrigins(...args),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    configNodes: () => Promise.resolve({ current_version_id: null, nodes: [] }),
  },
  ApiError: class ApiError extends Error {},
}));

async function mount() {
  render(() => <Channels />);
  await waitFor(() => expect(readOrigins).toHaveBeenCalled());
  await screen.findByText("Allowed origins");
}

describe("the Channels & payments screen", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    readOrigins.mockResolvedValue({ allowed: ["https://app.example.test"] });
    effectiveConfig.mockResolvedValue({ qr_ordering_enabled: true });
    selectTenant(TENANT.id, TENANT.name);
    selectStore(STORE.id, STORE.name);
  });
  afterEach(cleanup);

  it("links each group its moved cards are edited in now", async () => {
    await mount();
    const links = ["channels", "qr", "vendors"].map(
      (group) => document.querySelector(`[data-moved-to-settings="${group}"] a`) as HTMLAnchorElement | null,
    );
    expect(links.map((link) => link?.textContent)).toEqual([
      "Sales channels and payment methods",
      "QR ordering limits",
      "Delivery app policies",
    ]);
    expect(links[1]?.getAttribute("href")).toBe(`/t/${TENANT.id}/settings?store=${STORE.id}&node=qr`);
    expect(screen.queryByRole("button", { name: "Publish channels" })).toBeNull();
    expect(screen.queryByLabelText("Takeaway")).toBeNull();
  });

  it("takes down only the card whose read failed", async () => {
    readOrigins.mockRejectedValue(new Error("network down"));
    await mount();
    const qr = await screen.findByRole("switch", { name: "QR ordering" });
    await waitFor(() => expect(qr.getAttribute("aria-checked")).toBe("true"));
    expect(screen.getAllByText(/could not be read for this store/).length).toBe(1);
    expect(screen.queryByText(/network down/)).toBeNull();
    expect(screen.getByRole("button", { name: "Publish origins" })).toHaveProperty("disabled", true);
    expect(screen.getByRole("button", { name: "Publish QR ordering" })).toHaveProperty("disabled", false);
  });
});
