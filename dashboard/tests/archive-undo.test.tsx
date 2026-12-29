// Archiving a catalog row happens on the first click, and its message is the way back.
//
// It neither asked nor offered anything, behind a solid red button that promised worse. These drive
// the real tax class screen, with a cloud that answers a new version for each write, because the undo
// has to be written at the version the archive answered and not at the one the row was drawn with.

import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ToastHost } from "../src/components/Toast";
import { CatalogTaxClasses } from "../src/screens/catalog/TaxClasses";
import { selectTenant } from "../src/state/session";

const CHAIN = "01M22190WCY5PS7KCA7ET7H679";
let row = { tax_class_id: "01M2219TAX0000000000000000", name: "Food", status: "active", etag: "v1" };
const updateTaxClass = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listTaxClasses: () => Promise.resolve([row]),
    updateTaxClass: (...args: unknown[]) => updateTaxClass(...args),
  },
  ApiError: class ApiError extends Error {},
}));

beforeEach(() => {
  row = { ...row, status: "active", etag: "v1" };
  selectTenant(CHAIN, "Demo Pizza");
  updateTaxClass.mockImplementation((_id: string, _tenant: string, body: { status: string }, etag: string) => {
    if (etag !== row.etag) {
      return Promise.reject(new Error("somebody else changed this"));
    }
    row = { ...row, status: body.status, etag: `v${Number(row.etag.slice(1)) + 1}` };
    return Promise.resolve(row);
  });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("archiving a tax class", () => {
  it("is done at once and undone from its message, at the version it was archived at", async () => {
    render(() => (
      <>
        <CatalogTaxClasses />
        <ToastHost />
      </>
    ));
    const archive = await screen.findByRole("button", { name: "Archive" });
    fireEvent.click(archive);
    const undo = await screen.findByRole("button", { name: "Undo" });
    expect(row.status).toBe("archived");
    expect(within(undo.parentElement as HTMLElement).getByRole("button", { name: "Dismiss" })).toBeTruthy();

    fireEvent.click(undo);
    await waitFor(() => expect(row.status).toBe("active"));
    expect(updateTaxClass.mock.calls.map((call) => call[3] as string)).toEqual(["v1", "v2"]);
    // The way back is offered once: the message goes with the press, and a restore offers no undo.
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    expect(await screen.findByRole("button", { name: "Archive" })).toBeTruthy();
  });
});
