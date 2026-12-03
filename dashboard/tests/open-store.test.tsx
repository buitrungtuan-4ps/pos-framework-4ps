// "Mở cửa hàng" (ADR-0262 decision 5): read-only readiness from what the store runs, ✓ or ✗ per step
// in the order they must be done, each linking to its screen, and what blocks a step said in words.

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale } from "../src/i18n";
import { OPEN_STEPS, readiness } from "../src/lib/open-store";
import { OpenStore } from "../src/screens/OpenStore";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const configNodes = vi.fn();
const listDevices = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    configNodes: (...args: unknown[]) => configNodes(...args),
    listDevices: (...args: unknown[]) => listDevices(...args),
  },
  ApiError: class ApiError extends Error {},
}));

const nodes = (...keys: string[]) => ({
  current_version_id: null,
  nodes: keys.map((node) => ({ node, at_ms: 1, version_id: null })),
});

describe("readiness", () => {
  it("is ✗ everywhere for a fresh store, and names what comes first", () => {
    const steps = readiness({ published: new Set(), devices: 0 });
    expect(steps.every((state) => !state.done)).toBe(true);
    expect(steps.find((state) => state.step.id === "menu")?.waitsFor.map((step) => step.id)).toEqual(["settings", "tax"]);
    expect(steps.find((state) => state.step.id === "settings")?.waitsFor).toEqual([]);
  });

  it("is ✓ where the store runs what a step publishes, and frees the steps after it", () => {
    const steps = readiness({ published: new Set(["locale", "store_profile", "tax"]), devices: 1 });
    const by = (id: string) => steps.find((state) => state.step.id === id);
    expect(by("settings")?.done).toBe(true);
    expect(by("tax")?.done).toBe(true);
    expect(by("devices")?.done).toBe(true);
    expect(by("menu")?.done).toBe(false);
    expect(by("menu")?.waitsFor).toEqual([]);
    expect(by("channels")?.waitsFor.map((step) => step.id)).toEqual(["menu"]);
    // Half a step is not the step: the locale without the legal entity is not done.
    expect(readiness({ published: new Set(["locale"]), devices: 0 })[0]?.done).toBe(false);
  });

  it("lists the eight steps in the order they must be done", () => {
    expect(OPEN_STEPS.map((step) => step.id)).toEqual([
      "settings", "tax", "menu", "channels", "floor", "people", "devices", "einvoice",
    ]);
  });
});

describe("the screen", () => {
  beforeEach(() => {
    setLocale("vi");
    selectTenant(TENANT, "Chuỗi (demo)");
    selectStore(STORE, "Cửa hàng mới (demo)");
  });
  afterEach(() => {
    cleanup();
    selectStore("", "");
  });

  it("counts the steps done and links each to its screen for this store", async () => {
    configNodes.mockResolvedValue(nodes("locale", "store_profile", "tax", "menu"));
    listDevices.mockResolvedValue([{ status: "active" }, { status: "archived" }]);
    render(() => <OpenStore />);
    expect(await screen.findByText("Sẵn sàng bán ở Cửa hàng mới (demo): 4/8 bước")).toBeTruthy();
    const settings = screen.getByRole("link", { name: "1. Cài đặt cửa hàng và pháp nhân" });
    expect(settings.getAttribute("href")).toBe(`/t/${TENANT}/store-settings?store=${STORE}`);
    expect(screen.getByRole("link", { name: "3. Thực đơn có giá" }).getAttribute("href")).toBe(`/t/${TENANT}/catalog`);
    expect(screen.getAllByLabelText("Đã xong")).toHaveLength(4);
    expect(screen.getAllByLabelText("Chưa xong")).toHaveLength(4);
  });

  it("says what blocks a step on a fresh store", async () => {
    configNodes.mockResolvedValue(nodes());
    listDevices.mockResolvedValue([]);
    render(() => <OpenStore />);
    await waitFor(() => expect(screen.getByText("Sẵn sàng bán ở Cửa hàng mới (demo): 0/8 bước")).toBeTruthy());
    expect(screen.getByText("Cần làm trước: Cài đặt cửa hàng và pháp nhân, Thuế suất")).toBeTruthy();
  });
});
