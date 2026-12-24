// One "Máy & kích hoạt" screen per store (UX Phase 2): the Devices screen opens with the device
// roster and its one-time activation codes, then the printers and screens awaiting approval. The
// Activation route still draws the roster on its own.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { Activation } from "../src/screens/Activation";
import { Devices } from "../src/screens/Devices";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

// Every read answers "nothing yet": the screens' frames are what is asserted here.
vi.mock("../src/api/client", () => ({
  api: new Proxy(
    {},
    { get: () => () => Promise.resolve([]) },
  ),
  ApiError: class ApiError extends Error {},
}));

describe("Devices & activation", () => {
  beforeEach(() => {
    setLocale("vi");
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Chuỗi (demo)");
    selectStore("01STOREAAAAAAAAAAAAAAAAAAA", "Bến Thành (demo)");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
    selectStore("", "");
  });

  it("starts with adding a device and its code, then the devices awaiting approval", () => {
    render(() => <Devices />);
    expect(screen.getByRole("heading", { name: "Máy & kích hoạt" })).toBeTruthy();
    const roster = screen.getByText(t("activation.roster"));
    const pending = screen.getByText(t("devices.pending"));
    // The roster comes first on the page: adding a device is step 1.
    expect(roster.compareDocumentPosition(pending) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByRole("button", { name: t("activation.createDevice") })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("action.issue") })).toBeTruthy();
  });

  it("keeps the Activation screen, under its own title", () => {
    render(() => <Activation />);
    expect(screen.getByRole("heading", { name: t("activation.title") })).toBeTruthy();
    expect(screen.getByText(t("activation.roster"))).toBeTruthy();
  });
});
