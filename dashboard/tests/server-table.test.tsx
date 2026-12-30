// The fleet, the updates and the store tables read one page from the server (ADR-0098): what a poll
// costs does not grow with the chain, and the search and the sort are asked of the whole of it.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { MemoryRouter, Route } from "@solidjs/router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { ListFilter, PageRequest } from "../src/api/queries";
import { Fleet } from "../src/screens/Fleet";
import { Ota } from "../src/screens/Ota";
import { Stores } from "../src/screens/Stores";
import { selectTenant } from "../src/state/session";

let count = 1000;
const asked = vi.fn();
const whole = vi.fn();

/** Answers a page of `count` made-up stores, as the server would. */
function page(tenant: string, { limit, offset = 0 }: PageRequest, filter: ListFilter) {
  asked({ tenant, limit, offset, ...filter });
  const total = filter.q === "nowhere" ? 0 : count;
  const items = Array.from({ length: Math.max(0, Math.min(limit, total - offset)) }, (_, at) => ({
    store_id: `S${offset + at}`,
    name: `Store ${offset + at}`,
    status: "active",
    brand_id: null,
    etag: "v1",
    relay_backlog: 0,
    outbox_depth: 0,
    last_seen_at_ms: Date.now(),
    reported_at_ms: null,
    self_test_ok: null,
    installed_version: "0.14.1",
    online: true,
    config_current: true,
  }));
  return Promise.resolve({ items, total, limit, offset });
}

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({} as Record<string, unknown>, {
    get: (_target, name) => {
      if (name === "listFleetPage" || name === "listStoresPage") return page;
      if (name === "listFleet" || name === "listStores") return () => (whole(name), Promise.resolve([]));
      if (name === "taskHealth") return () => Promise.resolve({ healthy: true, tasks: [] });
      return () => Promise.resolve([]);
    },
  }),
}));

beforeEach(() => {
  vi.clearAllMocks();
  count = 1000;
  selectTenant("T1", "Made-up chain");
});
afterEach(cleanup);

const mount = (component: () => ReturnType<typeof Fleet>) =>
  render(() => (
    <MemoryRouter>
      <Route path="/" component={component} />
    </MemoryRouter>
  ));

describe("a table the server pages", () => {
  it.each([
    ["Fleet", Fleet],
    ["Ota", Ota],
    ["Stores", Stores],
  ])("%s reads twelve of a thousand stores and never the whole list", async (_name, component) => {
    mount(component);
    await screen.findByText("Store 0");
    expect(screen.getByText("1–12 of 1000")).toBeTruthy();
    expect(asked.mock.calls).toEqual([[{ tenant: "T1", limit: 12, offset: 0 }]]);
    expect(whole).not.toHaveBeenCalled();
  });

  it("asks the server for the next page, the order and the search, each from the first row", async () => {
    mount(Fleet);
    await screen.findByText("Store 0");
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByText("Store 12");

    fireEvent.click(screen.getByRole("button", { name: "Store" }));
    await waitFor(() => expect(asked).toHaveBeenLastCalledWith({ tenant: "T1", limit: 12, offset: 0, sort: "name", order: "asc" }));

    const box = screen.getByRole("searchbox");
    for (const text of ["no", "now", "nowhere"]) {
      fireEvent.input(box, { target: { value: text } });
    }
    await screen.findByText("No matching rows.");
    expect(asked).toHaveBeenLastCalledWith(
      { tenant: "T1", limit: 12, offset: 0, sort: "name", order: "asc", q: "nowhere" });
    expect(asked, "a pause in typing is one read").toHaveBeenCalledTimes(4);
  });

  it("steps back to the last page there is when the list shrank under it", async () => {
    count = 13;
    mount(Fleet);
    await screen.findByText("Store 0");
    count = 12;
    fireEvent.click(screen.getByRole("button", { name: "Next" }));
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(3));
    expect(asked).toHaveBeenLastCalledWith({ tenant: "T1", limit: 12, offset: 0 });
    expect(screen.getByText("Store 0")).toBeTruthy();
  });
});
