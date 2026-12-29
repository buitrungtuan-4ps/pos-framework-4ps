// A list that is read again while somebody uses it, such as the fleet during an incident. Each poll
// used to rebuild every row, so the focus fell off a row's button and an open row menu closed, and
// one dropped poll emptied the table. Pinned:
//
//   * a poll changes the cells that changed, and the row in use stays as it is;
//   * an age goes on growing in a row whose data did not change;
//   * a poll that fails keeps the rows, and says why and when they were read.

import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { For, Show } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { DataTable, RowActions } from "../src/components/kit";
import { ageAt } from "../src/lib/clock";
import { type AdminResource, createAdminResource, failureOf } from "../src/lib/resource";
import { selectTenant } from "../src/state/session";

type Row = { id: string; name: string; seen_at_ms: number };

/** Lets a resolved read reach the page. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("a live list", () => {
  let list: AdminResource<{ stores: Row[] }>;
  const read = vi.fn<() => Promise<{ stores: Row[] }>>();
  const START = Date.UTC(2026, 11, 28, 1);

  beforeEach(async () => {
    vi.useFakeTimers({ toFake: ["Date"], now: START });
    selectTenant("01M22190WCY5PS7KCA7ET7H679", "Demo Pizza Vietnam");
    read.mockResolvedValue({ stores: [{ id: "a", name: "Ben Thanh", seen_at_ms: START - 10_000 }, { id: "b", name: "Thao Dien", seen_at_ms: START - 10_000 }] });
    render(() => {
      list = createAdminResource((_tenant) => read(), { scope: "tenant", rowKey: "id" });
      return (
        <>
          <Show when={failureOf(list)}>{(message) => <p role="alert">{message()}</p>}</Show>
          <Show when={list.value()}>
            {(value) => (
              <DataTable
                columns={[
                  { key: "name", header: "Name", cell: (row) => row.name },
                  { key: "seen", header: "Seen", cell: (row) => <span>{ageAt(row.seen_at_ms)} s</span> },
                ]}
                rows={value().stores}
                empty={<p>none</p>}
                actionsHeader="Actions"
                actions={(row) => (
                  <RowActions label="Actions">
                    <For each={["Open"]}>{(act) => <button type="button">{`${act} ${row.id}`}</button>}</For>
                  </RowActions>
                )}
              />
            )}
          </Show>
        </>
      );
    });
    await settle();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("keeps the row in use when a poll changes others, or itself", async () => {
    const row = screen.getByText("Ben Thanh").closest("tr")!;
    fireEvent.click(within(row).getByRole("button", { name: "Actions" }));
    const act = within(row).getByText("Open a");
    act.focus();

    vi.setSystemTime(START + 15_000);
    read.mockResolvedValue({ stores: [{ id: "a", name: "Ben Thanh 2", seen_at_ms: START + 15_000 }, { id: "b", name: "Thao Dien", seen_at_ms: START - 10_000 }] });
    await list.refetch();
    expect(document.activeElement).toBe(act);
    expect(act.isConnected).toBe(true);
    expect(screen.getByText("Ben Thanh 2").closest("tr")).toBe(row);
    expect(within(row).getByText("0 s")).toBeTruthy();
    // The store that went quiet is the one an operator is watching.
    expect(screen.getByText("25 s")).toBeTruthy();
  });

  it("drops a row that is gone and adds one that is new", async () => {
    read.mockResolvedValue({ stores: [{ id: "c", name: "Ha Noi", seen_at_ms: START }, { id: "b", name: "Thao Dien", seen_at_ms: START }] });
    await list.refetch();
    expect(screen.queryByText("Ben Thanh")).toBeNull();
    expect(screen.getAllByRole("row").slice(1).map((row) => row.querySelector("td")?.textContent)).toEqual(["Ha Noi", "Thao Dien"]);
  });

  it("keeps the rows when a poll fails, says so, and stops saying so once one succeeds", async () => {
    read.mockRejectedValueOnce(new Error("no answer"));
    await list.refetch();
    expect(screen.getByText("Ben Thanh")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toMatch(/^Could not refresh\. This is what was read at .+ Error: no answer$/);
    await list.refetch();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
