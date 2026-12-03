// "● N thay đổi chưa áp dụng → Xem & áp dụng" (ADR-0262 decisions 1–3): pending pairs come from the
// cloud's dry run; one Áp dụng calls each node's own route in order; a refused pair stays, with its
// reason, and the others are applied.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { PendingBar } from "../src/components/PendingBar";
import { setLocale } from "../src/i18n";
import { applyPending, bounded, findPending, PENDING_NODES } from "../src/lib/pending";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const previewNode = vi.fn();
const publishTax = vi.fn();
const publishFloor = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    previewNode: (...args: unknown[]) => previewNode(...args),
    publishTax: (...args: unknown[]) => publishTax(...args),
    publishFloor: (...args: unknown[]) => publishFloor(...args),
  },
  ApiError: class ApiError extends Error {},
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
    expect(found).toEqual([
      { node: "tax", storeId: "s1", fields: 2 },
      { node: "floor", storeId: "s1", fields: 2 },
      { node: "tax", storeId: "s2", fields: 2 },
    ]);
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
    expect(PENDING_NODES[0]).toBe("tax");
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
    publishTax.mockResolvedValue({});
    publishFloor.mockRejectedValue(new Error("Một bàn trỏ tới trạm không có"));
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
    selectStore("", "");
    vi.clearAllMocks();
  });

  function mount() {
    const history = createMemoryHistory();
    history.set({ value: "/" });
    render(() => (
      <MemoryRouter history={history}>
        <Route path="*" component={PendingBar} />
      </MemoryRouter>
    ));
  }

  it("counts the changes not applied, and applies them with one Áp dụng", async () => {
    mount();
    expect(await screen.findByText("2 thay đổi chưa áp dụng cho Bến Thành (demo)")).toBeTruthy();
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
    await waitFor(() => expect(screen.getByText("1 thay đổi chưa áp dụng cho Bến Thành (demo)")).toBeTruthy());
  });

  it("is not shown to a role that may not apply, nor when nothing is pending", async () => {
    previewNode.mockResolvedValue({ unchanged: true, diff: null });
    mount();
    await waitFor(() => expect(previewNode).toHaveBeenCalled());
    expect(screen.queryByTestId("pending-bar")).toBeNull();
    cleanup();
    previewNode.mockClear();
    setActingAdmin({ id: "01ADMINBBBBBBBBBBBBBBBBBBB", email: "v@example.test", name: "V", role: "viewer", status: "active" });
    mount();
    expect(previewNode).not.toHaveBeenCalled();
  });
});
