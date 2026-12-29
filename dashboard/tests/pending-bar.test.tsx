// "● N thay đổi chưa áp dụng → Xem & áp dụng" (ADR-0262 decisions 1–3): pending pairs come from the
// cloud's dry run; one Áp dụng calls each node's own route in order; a refused pair stays, with its
// reason, and the others are applied.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PendingBar } from "../src/components/PendingBar";
import { setLocale } from "../src/i18n";
import { applyPending, bounded, findPending, MAX_STORES, PENDING_NODES } from "../src/lib/pending";
import { clearStaged, MAX_STAGED, stage, stagedFor } from "../src/lib/staged";
import { setApplyScope, storesIn } from "../src/lib/apply-scope";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const previewNode = vi.fn();
const publishTax = vi.fn();
const publishFloor = vi.fn();
const previewDraft = vi.fn();
const publishLocale = vi.fn();
const configNodes = vi.fn();
const publishMenu = vi.fn();
const publishChannels = vi.fn();
const listStores = vi.fn();
const STORES = [
  { store_id: STORE, name: "Bến Thành (demo)", brand_id: "brand-1", status: "active" },
  { store_id: "01STOREBBBBBBBBBBBBBBBBBBB", name: "Thảo Điền (demo)", brand_id: "brand-1", status: "active" },
  { store_id: "01STORECCCCCCCCCCCCCCCCCCC", name: "Hà Nội (demo)", brand_id: null, status: "active" },
];

vi.mock("../src/api/client", () => ({
  api: {
    previewNode: (...args: unknown[]) => previewNode(...args),
    publishTax: (...args: unknown[]) => publishTax(...args),
    publishFloor: (...args: unknown[]) => publishFloor(...args),
    publishLocale: (...args: unknown[]) => publishLocale(...args),
    configNodes: (...args: unknown[]) => configNodes(...args),
    publishMenu: (...args: unknown[]) => publishMenu(...args),
    publishChannels: (...args: unknown[]) => publishChannels(...args),
    listStores: () => listStores(),
    listBrands: () => Promise.resolve([{ brand_id: "brand-1", name: "Demo Pizza (demo)", status: "active" }]),
    listStoreGroups: () => Promise.resolve([]),
    listCountries: () => Promise.resolve([]),
  },
  ApiError: class ApiError extends Error {},
}));

vi.mock("../src/api/config-drafts", () => ({
  previewDraft: (...args: unknown[]) => previewDraft(...args),
  publishConfigDraft: vi.fn(),
  listConfigDrafts: () => Promise.resolve([]),
}));

describe("pending pairs", () => {
  it("are the nodes whose dry run would change something, and a failed dry run is not one", async () => {
    const found = await findPending(["s1", "s2"], async (node, store) => {
      if (node === "floor" && store === "s2") {
        throw new Error("unreachable");
      }
      return node === "tax" || node === "floor"
        ? { unchanged: false, diff: { rates: [], version: 2 } }
        : { unchanged: true, diff: null };
    });
    expect(found).toEqual({
      pairs: [
        { node: "tax", storeId: "s1", fields: 2 },
        { node: "floor", storeId: "s1", fields: 2 },
        { node: "tax", storeId: "s2", fields: 2 },
      ],
      failed: 1,
      stores: ["s1", "s2"],
    });
  });

  it("are looked for at the first 50 stores, and no more once the check is not wanted", async () => {
    const stores = Array.from({ length: MAX_STORES + 5 }, (_, at) => `s${at}`);
    const preview = vi.fn(async () => ({ unchanged: true, diff: null }));
    expect((await findPending(stores, preview)).stores).toHaveLength(MAX_STORES);
    preview.mockClear();
    await findPending(stores, preview, () => preview.mock.calls.length < 10);
    expect(preview.mock.calls.length).toBeLessThan(15);
  });

  it("are applied in order, and a refused one stays with its reason while the rest apply", async () => {
    const sent: string[] = [];
    const done = await applyPending(
      [
        { node: "floor", storeId: "s1", fields: 1 },
        { node: "tax", storeId: "s1", fields: 1 },
        { node: "tax", storeId: "s2", fields: 1 },
      ],
      async (node, store) => {
        sent.push(`${store}:${node}`);
        if (store === "s2") {
          throw new Error("no rates for this channel");
        }
      },
      (caught) => (caught as Error).message,
    );
    expect(sent.filter((call) => call.startsWith("s1"))).toEqual(["s1:tax", "s1:floor"]);
    expect(done.map((row) => row.outcome)).toEqual(["applied", "applied", "refused"]);
    expect(done[2]).toMatchObject({ outcome: "refused", reason: "no rates for this channel" });
  });

  it("run a few at a time", async () => {
    let running = 0;
    let most = 0;
    await bounded([1, 2, 3, 4, 5, 6, 7, 8, 9], 4, async () => {
      running += 1;
      most = Math.max(most, running);
      await new Promise((resolve) => setTimeout(resolve, 1));
      running -= 1;
    });
    expect(most).toBe(4);
    expect(PENDING_NODES.slice(0, 3)).toEqual(["locale", "store_profile", "tax"]);
  });
});

describe("the bar", () => {
  beforeEach(() => {
    setLocale("vi");
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
    selectTenant(TENANT, "Chuỗi (demo)");
    selectStore(STORE, "Bến Thành (demo)");
    previewNode.mockImplementation((_t: string, _s: string, node: string) =>
      Promise.resolve(node === "tax" || node === "floor" ? { unchanged: false, diff: { a: 1 } } : { unchanged: true, diff: null }),
    );
    listStores.mockResolvedValue(STORES);
    configNodes.mockResolvedValue({ current_version_id: null, nodes: [] });
    previewDraft.mockResolvedValue({ unchanged: true, diff: null });
    publishTax.mockResolvedValue({});
    publishFloor.mockRejectedValue(new Error("Một bàn trỏ tới trạm không có"));
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
    selectStore("", "");
    clearStaged();
    setApplyScope({ level: "store" });
    vi.clearAllMocks();
  });

  function mount(path = "/") {
    const history = createMemoryHistory();
    history.set({ value: path });
    render(() => (
      <MemoryRouter history={history}>
        <Route path="*" component={PendingBar} />
      </MemoryRouter>
    ));
  }

  it("counts the changes not applied, and applies them with one Áp dụng", async () => {
    mount();
    expect(await screen.findByText("2 thay đổi chưa áp dụng")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Xem & áp dụng" }));
    expect(screen.getByText("Thuế suất")).toBeTruthy();
    expect(screen.getByText("Sơ đồ bàn và bếp")).toBeTruthy();
    // After the apply the cloud says tax is applied; the floor was refused and stays.
    previewNode.mockImplementation((_t: string, _s: string, node: string) =>
      Promise.resolve(node === "floor" ? { unchanged: false, diff: { a: 1 } } : { unchanged: true, diff: null }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Áp dụng" }));
    await waitFor(() => expect(publishTax).toHaveBeenCalledWith(TENANT, STORE));
    await waitFor(() => expect(screen.getAllByText(/Một bàn trỏ tới trạm không có/).length).toBeGreaterThan(0));
    await waitFor(() => expect(screen.getByText("1 thay đổi chưa áp dụng")).toBeTruthy());
  });

  it("is not shown to a role that may not apply, nor when nothing is pending off a config screen", async () => {
    previewNode.mockResolvedValue({ unchanged: true, diff: null });
    mount(`/t/${TENANT}/reports`);
    await waitFor(() => expect(previewNode).toHaveBeenCalled());
    expect(screen.queryByTestId("pending-bar")).toBeNull();
    cleanup();
    previewNode.mockClear();
    setActingAdmin({ id: "01ADMINBBBBBBBBBBBBBBBBBBB", email: "v@example.test", name: "V", role: "viewer", status: "active" });
    mount();
    expect(previewNode).not.toHaveBeenCalled();
  });

  it("never says nothing is waiting when a check got no answer", async () => {
    previewNode.mockImplementation((_t: string, _s: string, node: string) =>
      node === "tax" ? Promise.reject(new Error("unreachable")) : Promise.resolve({ unchanged: true, diff: null }),
    );
    mount(`/t/${TENANT}/settings`);
    expect(await screen.findByText("Đang kiểm tra những gì chưa áp dụng…")).toBeTruthy();
    const part = await screen.findByTestId("pending-part");
    expect(part.textContent).toBe("1 lượt kiểm tra không có trả lời, nên có thể còn thay đổi đang chờ.");
    expect(screen.queryByText("Không có thay đổi chưa áp dụng")).toBeNull();
  });

  it("says how many of a large scope's stores it checked, and asks nothing of the rest", async () => {
    listStores.mockResolvedValue(
      Array.from({ length: 60 }, (_, at) => ({ store_id: `store-${at}`, name: `Quán ${at} (demo)`, brand_id: null, status: "active" })),
    );
    previewNode.mockResolvedValue({ unchanged: true, diff: null });
    setApplyScope({ level: "all" });
    mount(`/t/${TENANT}/settings`);
    const part = await screen.findByTestId("pending-part");
    expect(part.textContent).toBe("Đã kiểm tra 50 trong 60 cửa hàng. Chọn một thương hiệu, quốc gia hoặc nhóm để tới các cửa hàng còn lại.");
    expect(new Set(configNodes.mock.calls.map((call) => call[1])).size).toBeLessThanOrEqual(51);
    listStores.mockResolvedValue(STORES);
  });

  it("says a store whose menu node names no menu has its menu applied on the Menu screen", async () => {
    configNodes.mockResolvedValue({ current_version_id: null, nodes: [{ node: "menu", at_ms: 1, version_id: null }] });
    mount();
    const menu = await screen.findByTestId("pending-menu");
    expect(menu.textContent).toBe("Thực đơn của 1 cửa hàng: áp dụng một lần ở màn Thực đơn");
    expect(menu.getAttribute("href")).toBe(`/t/${TENANT}/catalog`);
  });

  it("carries the menu the store's node names, after tax, and applies it by that menu (ADR-0267)", async () => {
    const menuId = "01MENUAAAAAAAAAAAAAAAAAAAA";
    configNodes.mockResolvedValue({ current_version_id: null, nodes: [{ node: "menu", at_ms: 1, version_id: null, menu_id: menuId }] });
    previewNode.mockImplementation((_t: string, _s: string, node: string, args?: unknown) =>
      Promise.resolve(
        node === "menu" && (args as { menu_id?: string } | undefined)?.menu_id === menuId
          ? { unchanged: false, diff: { channels: [] } }
          : { unchanged: true, diff: null },
      ),
    );
    publishMenu.mockResolvedValue({});
    mount();
    expect(await screen.findByText("1 thay đổi chưa áp dụng")).toBeTruthy();
    expect(screen.queryByTestId("pending-menu")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Xem & áp dụng" }));
    expect(screen.getByText("Thực đơn")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Áp dụng" }));
    await waitFor(() => expect(publishMenu).toHaveBeenCalledWith(TENANT, STORE, menuId));
  });

  it("carries the channels a copy staged and applies them through their own route", async () => {
    stage({ node: "channels", storeId: STORE, args: { enabled: ["SALES_CHANNEL_DINE_IN"] } });
    previewNode.mockImplementation((_t: string, _s: string, node: string) =>
      Promise.resolve(node === "channels" ? { unchanged: false, diff: { channels: {} } } : { unchanged: true, diff: null }),
    );
    publishChannels.mockResolvedValue({});
    mount();
    expect(await screen.findByText("1 thay đổi chưa áp dụng")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Xem & áp dụng" }));
    fireEvent.click(screen.getByRole("button", { name: "Áp dụng" }));
    await waitFor(() => expect(publishChannels).toHaveBeenCalledWith(TENANT, STORE, ["SALES_CHANNEL_DINE_IN"]));
  });

  it("carries a form's unapplied edit, previews its body and applies it through its own route", async () => {
    const body = { country_code: "VN", currency_code: "VND", timezone: "Asia/Ho_Chi_Minh", cutoff_hour: 4 };
    previewNode.mockImplementation((_t: string, _s: string, node: string, args?: unknown) =>
      Promise.resolve(node === "locale" && args === body ? { unchanged: false, diff: { cutoff_hour: 4 } } : { unchanged: true, diff: null }),
    );
    publishLocale.mockResolvedValue({});
    stage({ node: "locale", storeId: STORE, args: body });
    mount();
    expect(await screen.findByText("1 thay đổi chưa áp dụng")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Xem & áp dụng" }));
    expect(screen.getByText("Ngôn ngữ, tiền tệ và giờ")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Áp dụng" }));
    await waitFor(() => expect(publishLocale).toHaveBeenCalledWith(TENANT, STORE, body));
  });
  it("applies to every store of a brand when the scope is the brand, naming each store", async () => {
    mount();
    expect(await screen.findByText("2 thay đổi chưa áp dụng")).toBeTruthy();
    const picker = screen.getByLabelText("Áp dụng cho:") as HTMLSelectElement;
    await waitFor(() => expect(picker.textContent).toContain("Thương hiệu Demo Pizza (demo)"));
    fireEvent.change(picker, { target: { value: "brand:brand-1" } });
    expect(await screen.findByText("4 thay đổi chưa áp dụng")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Xem & áp dụng" }));
    expect(screen.getAllByText(/Thảo Điền \(demo\)/).length).toBeGreaterThan(0);
    publishFloor.mockResolvedValue({});
    fireEvent.click(screen.getByRole("button", { name: "Áp dụng" }));
    await waitFor(() => expect(publishTax).toHaveBeenCalledTimes(2));
    expect(publishTax).toHaveBeenCalledWith(TENANT, "01STOREBBBBBBBBBBBBBBBBBBB");
  });
});

describe("a form's staged edit", () => {
  afterEach(clearStaged);

  it("keeps one entry per node and store, the newest, and at most the bound", () => {
    stage({ node: "locale", storeId: "s", args: 1 });
    stage({ node: "locale", storeId: "s", args: 2 });
    expect(stagedFor("s")).toEqual([{ node: "locale", storeId: "s", args: 2 }]);
    for (let at = 0; at < MAX_STAGED + 5; at += 1) {
      stage({ node: "capabilities", storeId: `store-${at}`, args: at });
    }
    expect(stagedFor("s")).toEqual([]);
    expect(stagedFor(`store-${MAX_STAGED + 4}`)).toHaveLength(1);
  });

});

describe("a scope's stores", () => {
  const stores = [
    { store_id: "a", brand_id: "b1", status: "active" },
    { store_id: "b", brand_id: "b1", status: "archived" },
    { store_id: "c", brand_id: null, status: "active" },
  ] as never;
  const groups = [{ group_id: "g", store_ids: ["c", "b"], status: "active" }] as never;

  it("are the store in context, a brand's or a group's active stores, or every active store", () => {
    expect(storesIn({ level: "store" }, "x", stores, groups)).toEqual(["x"]);
    expect(storesIn({ level: "brand", id: "b1" }, "x", stores, groups)).toEqual(["a"]);
    expect(storesIn({ level: "group", id: "g" }, "x", stores, groups)).toEqual(["c"]);
    expect(storesIn({ level: "all" }, "x", stores, groups)).toEqual(["a", "c"]);
  });
});
