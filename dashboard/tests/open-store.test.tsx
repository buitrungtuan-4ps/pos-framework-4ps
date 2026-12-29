// "Mở cửa hàng" (ADR-0262 decision 5): read-only readiness from what the store runs, ✓ or ✗ per step
// in the order they must be done, each linking to its screen, and what blocks a step said in words.

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale } from "../src/i18n";
import { OPEN_STEPS, readiness, symbolNeeded } from "../src/lib/open-store";
import { OpenStore } from "../src/screens/OpenStore";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const configNodes = vi.fn();
const listDevices = vi.fn();
const permissionsReadiness = vi.fn();
const effectiveConfig = vi.fn();
const listCountries = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    configNodes: (...args: unknown[]) => configNodes(...args),
    listDevices: (...args: unknown[]) => listDevices(...args),
    permissionsReadiness: (...args: unknown[]) => permissionsReadiness(...args),
    effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
    listCountries: (...args: unknown[]) => listCountries(...args),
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

  it("needs somebody holding a role at the store, not only a permissions node (ADR-0266)", () => {
    const people = (facts: Parameters<typeof readiness>[0]) =>
      readiness(facts).find((state) => state.step.id === "people")?.done;
    const published = new Set(["locale", "store_profile", "permissions"]);
    expect(people({ published, devices: 0, roleHeld: false })).toBe(false);
    expect(people({ published: new Set(), devices: 0, roleHeld: true })).toBe(true);
    // Unread (a console role without people.read), the node decides as before.
    expect(people({ published, devices: 0 })).toBe(true);
  });

  it("needs a symbol where the country issues e-invoices, and does not apply where it does not", () => {
    const einvoice = (invoicing: { needsSymbol: boolean | null; symbol: boolean }) =>
      readiness({ published: new Set(["einvoice"]), devices: 0, invoicing }).find(
        (state) => state.step.id === "einvoice",
      );
    expect(einvoice({ needsSymbol: true, symbol: false })?.done).toBe(false);
    expect(einvoice({ needsSymbol: true, symbol: true })?.done).toBe(true);
    expect(einvoice({ needsSymbol: false, symbol: false })).toMatchObject({ done: true, notApplicable: true });
    expect(einvoice({ needsSymbol: null, symbol: false })?.done).toBe(false);
  });

  it("reads the need for a symbol from the store's issue moment, else its country's", () => {
    const vn = (code: string) => (code === "VN" ? "EINVOICE_ISSUE_MOMENT_IMMEDIATE" : null);
    expect(symbolNeeded(null, "VN", vn)).toBe(true);
    expect(symbolNeeded(null, "JP", vn)).toBe(false);
    expect(symbolNeeded("EINVOICE_ISSUE_MOMENT_OFF", "VN", vn)).toBe(false);
    expect(symbolNeeded("EINVOICE_ISSUE_MOMENT_BATCH_WINDOW", "JP", vn)).toBe(true);
    expect(symbolNeeded(null, null, vn)).toBeNull();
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
    for (const read of [permissionsReadiness, effectiveConfig, listCountries]) {
      read.mockReset();
      read.mockRejectedValue(new Error("not read"));
    }
  });

  it("counts the steps done and links each to its screen for this store", async () => {
    configNodes.mockResolvedValue(nodes("locale", "store_profile", "tax", "menu"));
    listDevices.mockResolvedValue([{ status: "active" }, { status: "archived" }]);
    render(() => <OpenStore />);
    expect(await screen.findByText("Sẵn sàng bán ở Cửa hàng mới (demo): 4/8 bước")).toBeTruthy();
    const settings = screen.getByRole("link", { name: "1. Hồ sơ cửa hàng và ngôn ngữ" });
    expect(settings.getAttribute("href")).toBe(`/t/${TENANT}/settings?store=${STORE}&node=store`);
    expect(screen.getByRole("link", { name: "3. Thực đơn có giá" }).getAttribute("href")).toBe(`/t/${TENANT}/catalog`);
    expect(screen.getByRole("link", { name: /^4\. / }).getAttribute("href")).toBe(
      `/t/${TENANT}/settings?store=${STORE}&node=channels`,
    );
    expect(screen.getAllByLabelText("Đã xong")).toHaveLength(4);
    expect(screen.getAllByLabelText("Chưa xong")).toHaveLength(4);
  });

  it("says an e-invoice does not apply in a country without one, and a role-less store lacks people", async () => {
    configNodes.mockResolvedValue(nodes("locale", "store_profile", "permissions", "einvoice"));
    listDevices.mockResolvedValue([]);
    permissionsReadiness.mockResolvedValue({ roles: [{ people: 0 }] });
    effectiveConfig.mockResolvedValue({ locale: { country_code: "JP" }, einvoice: {} });
    listCountries.mockResolvedValue([{ code: "JP", setting_defaults: [] }]);
    render(() => <OpenStore />);
    expect(await screen.findByText("Sẵn sàng bán ở Cửa hàng mới (demo): 2/8 bước")).toBeTruthy();
    expect(screen.getByText("Không áp dụng: quốc gia của cửa hàng không dùng hóa đơn điện tử")).toBeTruthy();
  });

  it("says what blocks a step on a fresh store", async () => {
    configNodes.mockResolvedValue(nodes());
    listDevices.mockResolvedValue([]);
    render(() => <OpenStore />);
    await waitFor(() => expect(screen.getByText("Sẵn sàng bán ở Cửa hàng mới (demo): 0/8 bước")).toBeTruthy());
    expect(screen.getByText("Cần làm trước: Hồ sơ cửa hàng và ngôn ngữ, Thuế suất")).toBeTruthy();
  });
});
