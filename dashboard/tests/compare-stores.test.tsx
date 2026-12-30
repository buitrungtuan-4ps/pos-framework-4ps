// Reports compares the chain's stores with one read of one page, whatever the number of stores.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { MemoryRouter, Route } from "@solidjs/router";
import { afterEach, describe, expect, it, vi } from "vitest";

import { Reports } from "../src/screens/Reports";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";

const calls = vi.hoisted(() => ({ dailyRevenue: vi.fn(), revenueByStore: vi.fn() }));

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({} as Record<string, unknown>, {
    get: (_target, name) => calls[name as keyof typeof calls] ?? (() => Promise.resolve([])),
  }),
}));

vi.mock("../src/api/store-revenue", () => ({ revenueByStore: calls.revenueByStore }));

afterEach(cleanup);

describe("comparing stores", () => {
  it("reads one page of a thousand stores, and no store's own days", async () => {
    calls.dailyRevenue.mockResolvedValue([]);
    calls.revenueByStore.mockImplementation((_tenant: string, _window: unknown, page: { limit: number; offset: number }) =>
      Promise.resolve({
        items: Array.from({ length: page.limit }, (_, at) => ({
          store_id: `S${page.offset + at}`,
          name: `Store ${page.offset + at}`,
          currency_code: "VND",
          bills: 1,
          net: 1_000_000 - page.offset - at,
        })),
        total: 1000,
        ...page,
      }),
    );
    setActingAdmin({ id: "A1", email: "owner@example.test", role: "owner" } as never);
    selectTenant("T1", "Made-up chain");
    selectStore("", "");
    render(() => (
      <MemoryRouter>
        <Route path="/" component={Reports} />
      </MemoryRouter>
    ));
    fireEvent.click(await screen.findByRole("button", { name: "Compare stores" }));
    await screen.findByText("Store 0");
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByText("Store 12");
    expect(calls.revenueByStore.mock.calls.map((call) => call[2])).toEqual([
      { limit: 12, offset: 0 },
      { limit: 12, offset: 12 },
    ]);
    expect(calls.dailyRevenue).not.toHaveBeenCalled();
  });
});
