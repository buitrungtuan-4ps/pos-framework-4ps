// "How grants combine" on People (ADR-0296): the current rule, the preview of who would hold less
// at which store under the other one, and the switch that names the preview's digest, both ways.
// A stale preview reads the list again; without console.people.manage there is no switch. Fake
// staff codes and stores only; the preview names no person.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "../src/api/client";
import { GrantResolutionCard } from "../src/components/GrantResolutionCard";
import { setLocale } from "../src/i18n";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

const preview = (target: string, losses: unknown[], digest = "digest-1") => ({
  grant_resolution: target === "GRANT_RESOLUTION_UNION" ? "GRANT_RESOLUTION_MOST_SPECIFIC" : "GRANT_RESOLUTION_UNION",
  target,
  losses,
  people_affected: losses.length,
  stores_affected: losses.length > 0 ? 1 : 0,
  preview_digest: digest,
  truncated: false,
});
const LOSS = {
  employee_code: "F07",
  employee_id: "01EMPAAAAAAAAAAAAAAAAAAAAA",
  store_id: STORE,
  permissions_lost: ["billing.bill.void"],
  permissions_with_approval_lost: [],
  discount_ceiling_minor_before: 50000,
  discount_ceiling_minor_after: 20000,
};

const grantResolution = vi.fn();
const previewGrantResolution = vi.fn();
const setGrantResolution = vi.fn();
vi.mock("../src/api/grant-resolution", () => ({
  UNION: "GRANT_RESOLUTION_UNION",
  MOST_SPECIFIC: "GRANT_RESOLUTION_MOST_SPECIFIC",
  grantResolution: (...args: unknown[]) => grantResolution(...args),
  previewGrantResolution: (...args: unknown[]) => previewGrantResolution(...args),
  setGrantResolution: (...args: unknown[]) => setGrantResolution(...args),
}));
vi.mock("../src/api/client", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/api/client")>()),
  api: { listStores: () => Promise.resolve([{ store_id: STORE, name: "Fake Thảo Điền" }]) },
}));

const onPublished = vi.fn();
const mount = (canManage = true) =>
  render(() => <GrantResolutionCard tenant={TENANT} canManage={canManage} onPublished={onPublished} />);
const TO_MOST_SPECIFIC = "Switch to “Most specific only”";
/** Opens the confirmation with the card's button, then confirms with the dialog's. */
async function switchVia(name: string) {
  fireEvent.click(await screen.findByRole("button", { name }));
  fireEvent.click(screen.getAllByRole("button", { name }).at(-1)!);
}

describe("how grants combine", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setLocale("en");
    grantResolution.mockResolvedValue({ grant_resolution: "GRANT_RESOLUTION_UNION" });
    previewGrantResolution.mockResolvedValue(preview("GRANT_RESOLUTION_MOST_SPECIFIC", [LOSS]));
  });
  afterEach(() => cleanup());

  it("shows the current rule and who would lose which permission at which store", async () => {
    mount();
    expect(await screen.findByText("The chain uses: Add them all up.")).toBeTruthy();
    expect(previewGrantResolution).toHaveBeenCalledWith(TENANT, "GRANT_RESOLUTION_MOST_SPECIFIC");
    expect(screen.getByText(/1 person would hold less at 1 store\./)).toBeTruthy();
    expect(screen.getByText("F07")).toBeTruthy();
    expect(screen.getByText("Fake Thảo Điền")).toBeTruthy();
    expect(screen.getByText("Void a bill")).toBeTruthy();
    expect(screen.getByText("50000 → 20000")).toBeTruthy();
  });

  it("switches only after a confirmation that restates the impact, naming the preview's digest", async () => {
    setGrantResolution.mockResolvedValue({ grant_resolution: "GRANT_RESOLUTION_MOST_SPECIFIC", stores: [] });
    mount();
    fireEvent.click(await screen.findByRole("button", { name: TO_MOST_SPECIFIC }));
    expect(setGrantResolution).not.toHaveBeenCalled();
    expect(screen.getByText(/1 person would hold less at 1 store\. Each person listed loses/)).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: TO_MOST_SPECIFIC }).at(-1)!);
    await waitFor(() =>
      expect(setGrantResolution).toHaveBeenCalledWith(TENANT, "GRANT_RESOLUTION_MOST_SPECIFIC", "digest-1"),
    );
    expect(onPublished).toHaveBeenCalledWith({ grant_resolution: "GRANT_RESOLUTION_MOST_SPECIFIC", stores: [] });
    await waitFor(() => expect(grantResolution).toHaveBeenCalledTimes(2));
  });

  it("offers the way back to adding them all up, where nobody loses anything", async () => {
    grantResolution.mockResolvedValue({ grant_resolution: "GRANT_RESOLUTION_MOST_SPECIFIC" });
    previewGrantResolution.mockResolvedValue(preview("GRANT_RESOLUTION_UNION", [], "digest-back"));
    setGrantResolution.mockResolvedValue({ grant_resolution: "GRANT_RESOLUTION_UNION", stores: [] });
    mount();
    expect(await screen.findByText("Nobody would lose a permission at any store.")).toBeTruthy();
    await switchVia("Switch to “Add them all up”");
    await waitFor(() =>
      expect(setGrantResolution).toHaveBeenCalledWith(TENANT, "GRANT_RESOLUTION_UNION", "digest-back"),
    );
  });

  it("reads the list again when the preview went stale", async () => {
    setGrantResolution.mockRejectedValue(new ApiError(409, "preview is stale", "FAILED_PRECONDITION"));
    mount();
    await switchVia(TO_MOST_SPECIFIC);
    expect(await screen.findByText(/People or roles changed since this list was read/)).toBeTruthy();
    await waitFor(() => expect(previewGrantResolution).toHaveBeenCalledTimes(2));
  });

  it("shows a missing permission as “You need: …”, and no switch without manage", async () => {
    grantResolution.mockRejectedValue(
      new ApiError(403, "insufficient permissions", "PERMISSION_DENIED", [], false, "billing.bill.void"),
    );
    mount();
    expect(await screen.findByText("You need: Void a bill. Ask someone who holds it.")).toBeTruthy();
    cleanup();
    grantResolution.mockResolvedValue({ grant_resolution: "GRANT_RESOLUTION_UNION" });
    mount(false);
    expect(await screen.findByText("Only someone who can manage people can switch.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: TO_MOST_SPECIFIC })).toBeNull();
  });
});
